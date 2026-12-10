#!/bin/bash
#
# run-tests.sh — THE definition of "green" for this repo.
#
# CI runs this script and nothing else (.github/workflows/ci.yml): on Linux
# for every push, and on macOS too while a release is in the making (the workspace version has no tag yet) or for a manual run, so there is exactly one answer to "does this tree
# pass?" and it is the same answer here and there. Two gates that must be kept
# in sync always drift; one gate cannot. Anything you want CI to check belongs
# in this file, not in a workflow.
#
# The three exceptions are declared, not accidental: the wasm32 dependency gate
# needs a cross-compilation target installed, the MSRV check needs the
# toolchain that `rust-version` in Cargo.toml names, and the RustSec audit
# needs the network and a fresh advisory database. Each stays its own CI job
# because each needs something a developer's laptop does not reliably have.
#
# Order is deliberate: seconds-long gates (format, lint, leak) run before
# minutes-long ones, so a tree that cannot pass `cargo fmt` learns it in
# seconds. Every leg still runs — the script reports ALL failures, never just
# the first, because a run that stops at the first problem makes you pay the
# full wall-clock cost once per problem.
#
# The engine workspace lives at the repo root (Cargo.toml + crates/ + xtask/),
# so tests run from $ROOT directly — there is no engine/ subdir. The private
# registry and the internal CI guards are not part of the
# open repo; they live in the sibling private repo and run there.

ROOT=$(cd "$(dirname "$0")" && pwd)
FAILED=()

# The archive cache of this run. `memstead install` keeps every archive it
# resolves in the user's archive cache, and a test that installs without
# naming a cache of its own would leave its fixtures there. Every leg below
# reads and writes this directory instead, and it goes when the run ends.
MEMSTEAD_MEM_CACHE=$(mktemp -d "${TMPDIR:-/tmp}/memstead-test-cache.XXXXXX")
export MEMSTEAD_MEM_CACHE
trap 'rm -rf "${MEMSTEAD_MEM_CACHE:?}"' EXIT

echo ""
echo "══════════════════════════════════"
echo "  Lint: rustfmt + clippy"
echo "══════════════════════════════════"
# Byte-identical to the commands CI runs. If you change one, change it HERE —
# CI has no copy of its own; see the header note.
if (cd "$ROOT" \
  && cargo fmt --check \
  && cargo clippy --workspace --all-targets -- -D warnings); then
  echo "  ✓ rustfmt + clippy passed"
else
  FAILED+=("lint")
  echo "  ✗ rustfmt + clippy FAILED"
fi

echo ""
echo "══════════════════════════════════"
echo "  Guards: nothing private or internal leaks to the public tree"
echo "══════════════════════════════════"
if "$ROOT/scripts/leak-scan.sh" "$ROOT" \
  && "$ROOT/scripts/check-no-plan-refs.sh" \
  && "$ROOT/scripts/check-no-mechanism-leak.sh" \
  && "$ROOT/scripts/check-restart-disclosure.sh"; then
  echo "  ✓ publication guards passed"
else
  FAILED+=("guards")
  echo "  ✗ publication guards FAILED"
fi

echo ""
echo "══════════════════════════════════"
echo "  Testing: engine (Rust)"
echo "══════════════════════════════════"
if (cd "$ROOT" && cargo nextest run --workspace); then
  echo "  ✓ engine passed"
else
  FAILED+=("engine")
  echo "  ✗ engine FAILED"
fi

echo ""
echo "══════════════════════════════════"
echo "  Testing: CLI operator build (--features registry-ops)"
echo "══════════════════════════════════"
# `memstead admin` and `memstead domain` are compiled only under the CLI
# crate's `registry-ops` feature (the registry operator's own build); the
# default build above never sees them. This leg lints and tests the crate
# with the feature on, so the gated trees stay green without a second
# workspace run. It shares the target dir with the engine leg on purpose:
# two CLI tests spawn `target/debug/memstead-mcp`, which the engine leg
# built. The feature build uplifts `target/debug/memstead` as the operator
# binary, so the leg ends by rebuilding the default one — every later leg
# (prose-vs-binary, verify-gate, binary integrity) reads that path and
# must see the binary the installer ships.
if (cd "$ROOT" \
  && cargo clippy -p memstead-cli --all-targets --features registry-ops -- -D warnings \
  && cargo nextest run -p memstead-cli --features registry-ops \
  && cargo build -p memstead-cli); then
  echo "  ✓ CLI operator build passed"
else
  FAILED+=("cli-registry-ops")
  echo "  ✗ CLI operator build FAILED"
fi

echo ""
echo "══════════════════════════════════"
echo "  Testing: doctests (cargo test --doc)"
echo "══════════════════════════════════"
# nextest skips doctests by design, so without this leg every doc example
# in the crates was a stated API contract that never executed anywhere —
# not locally, not in CI.
#
# Scoped, not --workspace: rustdoc must fully process every named crate
# just to LOOK for doctests, serially — on the biggest crates that is
# minutes of wall clock for zero tests found. So the leg runs only the
# crates that carry at least one RUNNABLE doc fence: a bare ``` opener,
# or one whose info string is drawn from the doctest vocabulary (rust,
# no_run, should_panic, compile_fail, edition20xx, standalone_crate).
# Fences tagged json/text/toml/js and `ignore` fences are never compiled
# by rustdoc, so they earn no rustdoc pass (the old raw grep counted
# them, which kept four provably empty crates on this roster). The scan
# pairs openers with closers, so closing fences cannot count as openers.
# The roster check is two-way: a crate that gains a runnable fence while
# missing here fails the leg, and a listed crate whose last runnable
# fence disappeared fails too — the roster can neither silently narrow
# nor silently bloat.
DOCTEST_CRATES=(memstead-base)
has_runnable_doctests() {
  python3 - "$1" <<'PY'
import pathlib, re, sys
RUNNABLE = re.compile(r"rust|no_run|should_panic|compile_fail|standalone_crate|edition\d{4}")
DOC_FENCE = re.compile(r"^\s*//[/!]\s*```(.*)$")
DOC_LINE = re.compile(r"^\s*//[/!]")
root = pathlib.Path(sys.argv[1])
for f in sorted(root.rglob("*.rs")):
    in_fence = False
    for line in f.read_text(errors="ignore").splitlines():
        m = DOC_FENCE.match(line)
        if not m:
            if in_fence and not DOC_LINE.match(line):
                in_fence = False  # doc block ended, fence cannot span it
            continue
        if in_fence:
            in_fence = False  # closing fence
            continue
        in_fence = True
        info = m.group(1).strip().strip("`")
        tokens = [t for t in re.split(r"[,\s]+", info) if t]
        if not tokens or all(RUNNABLE.fullmatch(t) for t in tokens):
            sys.exit(0)  # runnable opener found
sys.exit(1)
PY
}
DOCTEST_ROSTER_OK=1
for d in "$ROOT"/crates/*/; do
  name=$(basename "$d")
  if has_runnable_doctests "$d/src"; then
    case " ${DOCTEST_CRATES[*]} " in
      *" $name "*) ;;
      *)
        DOCTEST_ROSTER_OK=0
        echo "  ✗ crate '$name' carries runnable doctests but is not in DOCTEST_CRATES — add it"
        ;;
    esac
  else
    case " ${DOCTEST_CRATES[*]} " in
      *" $name "*)
        DOCTEST_ROSTER_OK=0
        echo "  ✗ crate '$name' is in DOCTEST_CRATES but has no runnable doctest fence — remove it"
        ;;
    esac
  fi
done
DOCTEST_ARGS=()
for c in "${DOCTEST_CRATES[@]}"; do DOCTEST_ARGS+=("-p" "$c"); done
if [ "$DOCTEST_ROSTER_OK" = "1" ] \
  && (cd "$ROOT" && cargo test --doc "${DOCTEST_ARGS[@]}"); then
  echo "  ✓ doctests passed"
else
  FAILED+=("doctests")
  echo "  ✗ doctests FAILED"
fi

# The Rust gate must not hard-depend on node. Every node leg
# below shares this check; a node-less environment skips each one LOUDLY
# (a degraded green that names what was not checked), never silently.
HAS_NODE=0
if command -v node >/dev/null 2>&1; then HAS_NODE=1; fi

echo ""
echo "══════════════════════════════════"
echo "  Gate: docs-site guard prebuild"
echo "══════════════════════════════════"
# The prebuild (docs-site/scripts/prebuild.mjs) renders the reference
# pages from this tree (`cargo run -p xtask -- generate-docs`: a help
# string or tool description the extractor cannot render fails here,
# which is the whole docs gate now that no reference is committed) and
# carries the skills roster guard: it reads the live SKILL.md
# directories, asserts the roster is exactly the expected set, and
# throws on drift. Before this leg the guard ran only in the post-merge
# deploy workflow — a guard that can only fail AFTER the tree merged.
# Node-free environments skip loudly: a skip is a degraded mode, not a
# silent pass.
if [ "$HAS_NODE" = 1 ]; then
  if (cd "$ROOT" && node docs-site/scripts/prebuild.mjs); then
    echo "  ✓ docs-site guard prebuild passed"
  else
    FAILED+=("docs-site-guards")
    echo "  ✗ docs-site guard prebuild FAILED"
  fi
else
  echo "  ⚠⚠⚠ SKIPPED — node is not installed. The docs-site guards did NOT run:"
  echo "  ⚠⚠⚠   - skills roster guard (roster set, frontmatter, invocation posture)"
  echo "  ⚠⚠⚠   - the reference render (generate-docs) and the glossary prebuild"
  echo "  ⚠⚠⚠ A green run WITHOUT node is a degraded green. Install node to close it."
fi

echo ""
echo "══════════════════════════════════"
echo "  Gate: plugin must not call git against mem-repo"
echo "══════════════════════════════════"
# Plugin code must reach mem-repo via memstead-cli (subprocess) or
# memstead-mcp (MCP); writes go through MCP. No carve-outs — plugin code
# runs no git at all.
if "$ROOT/scripts/check-plugin-architecture.sh"; then
  echo "  ✓ plugin architecture guard passed"
else
  FAILED+=("plugin-architecture")
  echo "  ✗ plugin architecture guard FAILED"
fi

echo ""
echo "══════════════════════════════════"
echo "  Lint: plugin roster prose discipline"
echo "══════════════════════════════════"
# Its own named leg (not a glob inside the node-test leg): router line
# caps, no mechanism-term narration, no retired vocabulary, medium-neutral
# descriptions. See the checker header for the full rule/scope map.
if [ "$HAS_NODE" = 1 ]; then
  if (cd "$ROOT" && node scripts/check-skill-prose.mjs); then
    echo "  ✓ plugin roster prose lint passed"
  else
    FAILED+=("plugin-skill-prose")
    echo "  ✗ plugin roster prose lint FAILED"
  fi
else
  echo "  ⚠⚠⚠ SKIPPED — node is not installed. The roster prose lint did NOT run."
fi

echo ""
echo "══════════════════════════════════"
echo "  Testing: plugin (node --test)"
echo "══════════════════════════════════"
if [ "$HAS_NODE" = 1 ]; then
  if (cd "$ROOT" && node --test plugins/claude-code/hooks/*.test.js plugins/claude-code/skills/ingest/scripts/*.test.js plugins/claude-code/scripts/*.test.mjs scripts/*.test.mjs); then
    echo "  ✓ plugin tests passed"
  else
    FAILED+=("plugin-tests")
    echo "  ✗ plugin tests FAILED"
  fi
else
  echo "  ⚠⚠⚠ SKIPPED — node is not installed. The plugin hook/router/script tests did NOT run."
fi

echo ""
echo "══════════════════════════════════"
echo "  Testing: workspace format schemas (v1)"
echo "══════════════════════════════════"
# The v1 format schemas live under docs/schemas (dev/docs tooling, not
# plugin payload). The validator test covers metaschema shape + every
# example. The round-trip pin (init output validates against
# v1/binding.schema.json) is split: the JS half lives in the v1 validator
# test; the Rust half (init still emits that golden) is in memstead-cli's
# suite.
if [ "$HAS_NODE" = 1 ]; then
  if (cd "$ROOT" && node --test docs/schemas/memstead-plugin/v1/validator.test.mjs); then
    echo "  ✓ workspace format schemas passed"
  else
    FAILED+=("format-schemas")
    echo "  ✗ workspace format schemas FAILED"
  fi
else
  echo "  ⚠⚠⚠ SKIPPED — node is not installed. The workspace format-schema validators did NOT run."
fi

echo ""
echo "══════════════════════════════════"
echo "  Gate: the public prose describes the binary"
echo "══════════════════════════════════"
# Every `memstead <cmd>` and long flag in a fenced shell block or a `run:`
# line of the public prose set (README, CONTRIBUTING, GLOSSARY, VISION,
# the examples README, docs/ minus the divergence corpus, the docs-site
# guides and concepts, the plugin's markdown) must resolve against the
# binary the engine leg built, and every relative link must exist. The
# generated reference was the only machine-gated prose for weeks while
# the README, the guides and the plugin described flags no published
# binary accepted. The checker (ci/check_prose.py) hard-codes no path:
# the file set is computed here, the binary is an argument, and
# xtask release runs the same checker at whole-file scope over the
# top-level markdown of the site that documents the release. Its own
# fixtures run first, so a checker that stopped seeing
# defects would fail here before it could pass anything.
if [ -x "$ROOT/target/debug/memstead" ]; then
  PROSE_SET="$( { cd "$ROOT" && ls README.md CONTRIBUTING.md GLOSSARY.md VISION.md examples/README.md 2>/dev/null; \
      find docs -name '*.md' -not -path 'docs/proof/divergence/*' -not -path 'docs/proof/blind-battery/*/*'; \
      find docs-site/src/content/docs/guides docs-site/src/content/docs/concepts \( -name '*.md' -o -name '*.mdx' \) 2>/dev/null; \
      find plugins/claude-code -name '*.md'; } | sort -u )"
  if (cd "$ROOT" && python3 ci/check_prose.py --self-test ci/fixtures/prose >/dev/null \
      && echo "$PROSE_SET" | xargs python3 ci/check_prose.py --memstead target/debug/memstead \
           --scope fenced --allow xtask/docs-guard-allow.txt --routes-root docs-site/src/content/docs); then
    echo "  ✓ public prose resolves against the binary"
  else
    FAILED+=("prose-vs-binary")
    echo "  ✗ public prose does NOT resolve against the binary (or the checker's fixtures failed)"
  fi
else
  FAILED+=("prose-vs-binary")
  echo "  ✗ no target/debug/memstead — the prose-vs-binary gate could not run"
fi

echo ""
echo "══════════════════════════════════"
echo "  Gate: the documented verify-in-CI example still works"
echo "══════════════════════════════════"
# The guide prints a GitHub Actions job strangers copy. A printed example
# nobody runs rots silently, so the same command runs here against the
# committed fixture in both polarities (clean -> 0, drifted -> 6) plus an
# operational failure (-> 3, never 6). The harness also asserts the guide
# still prints the command it runs, so the example and the exercise cannot
# drift apart. Needs the full-feature binary the engine leg above built.
if [ -x "$ROOT/target/debug/memstead" ]; then
  if (cd "$ROOT" && python3 ci/verify_gate.py --memstead target/debug/memstead); then
    echo "  ✓ verify-in-CI example exercised"
  else
    FAILED+=("verify-gate-example")
    echo "  ✗ the documented verify-in-CI example FAILED"
  fi
else
  FAILED+=("verify-gate-example")
  echo "  ✗ no target/debug/memstead — the verify-in-CI gate could not run"
  echo "    (a gate that silently skips is a gate that silently stops gating;"
  echo "     the engine leg above builds this binary, so its absence is a bug)"
fi

echo ""
echo "══════════════════════════════════"
echo "  Gate: the blind battery's instrument still works"
echo "══════════════════════════════════"
# ci/blind_battery.py is the committed form of the mem-versus-source
# battery (docs/proof/blind-battery/). Its readers and graders are agents
# and never run here; the mechanical parts (citation stripping, the A/B
# order, the tally that maps verdicts back to a side) are what a later
# run compares through, so they are exercised on fixtures every run.
if python3 "$ROOT/ci/blind_battery.py" --self-test >/dev/null; then
  echo "  ✓ blind battery self-test"
else
  FAILED+=("blind-battery-selftest")
  echo "  ✗ ci/blind_battery.py --self-test FAILED"
fi

echo ""
echo "══════════════════════════════════"
echo "  Gate: target/debug/memstead answers"
echo "══════════════════════════════════"
# A green run leaves behind a binary that is what its path says it is.
# Only checked when the binary exists (a docs-only tree may never build it).
if [ -x "$ROOT/target/debug/memstead" ]; then
  if "$ROOT/target/debug/memstead" mem --help >/dev/null 2>&1; then
    echo "  ✓ binary intact (mem subcommand answers)"
  else
    FAILED+=("binary-integrity")
    echo "  ✗ target/debug/memstead does not answer `mem --help`"
  fi
else
  echo "  (no target/debug/memstead built — nothing to check)"
fi

echo ""
if [ ${#FAILED[@]} -eq 0 ]; then
  if [ "$HAS_NODE" = 1 ]; then
    echo "All passed."
  else
    echo "All passed — DEGRADED: node legs (docs-site guards, prose lint, plugin tests, format schemas) were SKIPPED."
  fi
  exit 0
else
  echo "Failed: ${FAILED[*]}"
  exit 1
fi
