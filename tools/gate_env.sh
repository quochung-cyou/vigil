# The environment every gate, verify and deploy run gives its steps: sourced by tools/gate.sh,
# tools/verify_patch.sh and tools/deploy_web.sh. verify_patch's web-test step sources the
# patched tree's copy, so a patch that changes this environment has its tests run in it before
# it lands (the gate runs them in it after).
#
# Every browser they start renders in SwiftShader, never on the shared GPU (the user's compute
# jobs; GPU Chrome beside them is torn down, Xid 109): web/tools/lib/probeBrowser.mjs refuses
# any other --gl while this is set, and tools/browsers/gl_guard.py checks every command that
# starts one names it.
export VIGIL_BROWSER_GL=swiftshader
# And no cargo test runs vigil-optics' GPU tests on it unless asked (VIGIL_OPTICS_SKIP_GPU_TESTS=0):
# the same default tools/verify_slot.sh gives each verify and CMD it launches.
export VIGIL_OPTICS_SKIP_GPU_TESTS="${VIGIL_OPTICS_SKIP_GPU_TESTS:-1}"

# web_shadow SRC DST: make DST one run's own view of the node_modules SRC (#190), for a tree whose
# web/node_modules links to DST: a link to each of SRC's packages, its .bin and its .package-lock.json;
# every other hidden entry is DST's own, never SRC's: .tmp (the TypeScript buildinfo web/tsconfig.*.json
# name), .vite and .vite-temp (vite's cache and its bundled config), .vitest-cache (vitest's module
# cache), and any cache a tool adds there later. So no run reads a buildinfo or cache another run wrote,
# with no web/ config change. DST is a directory named node_modules: Node finds the packages from a
# file inside it (vite's .vite-temp config bundle) by looking in its parents' node_modules, as it does
# from SRC. SRC must be a node_modules (it has .bin) and not itself a view (a view's .vigil-shadow
# names its SRC); DST must not be SRC.
web_shadow() {
  local src dst="$2"
  src=$(readlink -f "$1") && [ -d "$src/.bin" ] || { echo "web_shadow: $1 is not a node_modules (no .bin)" >&2; return 1; }
  [ ! -e "$src/.vigil-shadow" ] || { echo "web_shadow: $1 is a run's own view (.vigil-shadow), not a node_modules" >&2; return 1; }
  [ "$(basename "$dst")" = node_modules ] || { echo "web_shadow: $dst is not named node_modules" >&2; return 1; }
  mkdir -p "$dst" || return 1
  [ "$(readlink -f "$dst")" != "$src" ] || { echo "web_shadow: $dst is $src itself" >&2; return 1; }
  find "$src" -mindepth 1 -maxdepth 1 ! -name '.*' -print0 | xargs -0 -r ln -sfn -t "$dst" || return 1
  ln -sfn "$src/.bin" "$dst/.bin" || return 1
  if [ -e "$src/.package-lock.json" ]; then ln -sfn "$src/.package-lock.json" "$dst/.package-lock.json" || return 1; fi
  printf '%s\n' "$src" > "$dst/.vigil-shadow"
}

# web_build_in_shadow EXPORT_DIR SHADOW_ROOT: the deploy's web build (`npm run build` in EXPORT_DIR/web,
# web/package.json's `tsc -b && vite build`), in a node_modules view of its own run (web_shadow) at
# SHADOW_ROOT/<n>/node_modules, a new <n> every run (nothing is deleted), made from the node_modules
# EXPORT_DIR/web/node_modules links to. An export's files carry its commit's time, so were web/'s
# projects incremental, a buildinfo another run left would be newer than all of them and `tsc -b`
# would take them as up to date without checking (#190; today they are not, and it checks them all);
# in a fresh view it finds none either way, and no run writes the checkout's own. With SHADOW_ROOT empty, EXPORT_DIR is a
# checkout's own working tree (tools/deploy_web.sh --dry-run without --head, never a deploy): built as
# it is, in its own node_modules.
web_build_in_shadow() {
  local web="$1/web" root="$2" src n=1
  if [ -z "$root" ]; then (cd "$web" && npm run build); return; fi
  root=$(realpath -m "$root")   # the link below resolves from web/, so it names the view absolutely
  [ -L "$web/node_modules" ] || { echo "web_build_in_shadow: $web/node_modules is not a link to a node_modules" >&2; return 1; }
  src=$(readlink -f "$web/node_modules") || return 1
  if [ -e "$src/.vigil-shadow" ]; then src=$(head -1 "$src/.vigil-shadow"); fi   # a view's own source
  while [ -e "$root/$n" ]; do n=$((n + 1)); done
  web_shadow "$src" "$root/$n/node_modules" || return 1
  ln -sfn "$root/$n/node_modules" "$web/node_modules" || return 1
  echo "web build in $root/$n/node_modules (its own node_modules view of $src)"
  (cd "$web" && npm run build)
}
