#!/usr/bin/env bash
# 去 axiom 的 stdlib 探针：把 6 个容器方法契约的后件逐函数转为真证明义务，
# 结果追加到 lasatong/docs/spec/proof-log.md，产物留在 /tmp/probe-*。
#
# De-axiomed stdlib probe: turns the 16 container-method postconditions into
# real proof obligations, per function, and appends the verdict to
# lasatong/docs/spec/proof-log.md.
#
# 用法 / usage:
#   scripts/probe-stdlib.sh          # 6 个函数各跑一遍
#   scripts/probe-stdlib.sh reverse  # 只跑某一个
set -o pipefail

cd "$(dirname "$0")/.."
mkdir -p logs

probe_dir=/tmp/probe-stdlib
proj_dir=/tmp/probe-proj
target="${1:-}"

build_probe() {
  local fun="$1" tag="$2"
  rm -rf "/tmp/probe-${tag}"
  mkdir -p "/tmp/probe-${tag}"
  cp stdlib/* "/tmp/probe-${tag}/" 2>/dev/null || cp -r stdlib/. "/tmp/probe-${tag}/"

  python3 - "$fun" "/tmp/probe-${tag}/list.subl" <<'PYEOF'
import re, sys
fun, path = sys.argv[1], sys.argv[2]
lines = open(path).read().split('\n')

def body_range(lines, fun):
    start = next(i for i, l in enumerate(lines) if l.startswith(f'fun List[T].{fun}'))
    body_open = next(i for i in range(start, len(lines)) if '{' in lines[i])
    depth = 0
    for i in range(body_open, len(lines)):
        depth += lines[i].count('{') - lines[i].count('}')
        if depth == 0:
            return body_open, i
    raise RuntimeError('unterminated')

lo, hi = body_range(lines, fun)
kept = [l for i, l in enumerate(lines) if not (lo < i < hi and l.lstrip().startswith('axiom '))]
open(path, 'w').write('\n'.join(kept))
PYEOF

  mkdir -p "/tmp/proj-${tag}"
  printf 'fun main(): IO[Null] = do { print("x") }\n' > "/tmp/proj-${tag}/main.subl"
  printf 'mount stdlib /tmp/probe-%s\n' "$tag" > "/tmp/proj-${tag}/.settings"
}

run_one() {
  local fun="$1" tag="$2"
  build_probe "$fun" "$tag"
  local log="logs/probe-${tag}-$(date +%Y%m%d-%H%M%S).log"
  local start end code
  start=$(date +%s)
  timeout 600 ./target/release/subl-frontend check "/tmp/proj-${tag}" >"$log" 2>&1
  code=$?
  end=$(date +%s)
  local verdict
  if [ "$code" -eq 0 ]; then verdict="ok"; else verdict="UNPROVEN"; fi
  printf '| %s | probe `%s`（去 axiom） | %s | %ss | `%s` |\n' \
    "$(date +%Y-%m-%d\ %H:%M)" "$fun" "$verdict" "$((end - start))" "$log" >> lasatong/docs/spec/proof-log.md
  echo "  $fun: $verdict ($((end - start))s) -> $log"
}

if [ ! -x ./target/release/subl-frontend ]; then
  echo "building subl-frontend (release)…"
  cargo build -p subl-frontend --release || exit 1
fi

echo "probe-stdlib: 16 后件中可证的函数会被记为 ok，其余记 UNPROVEN"
case "$target" in
  filter) run_one filter f ;;
  map)    run_one map m ;;
  append) run_one append a ;;
  reverse) run_one reverse r ;;
  take)   run_one take t ;;
  drop)   run_one drop d ;;
  "")
    for pair in "filter f" "map m" "append a" "reverse r" "take t" "drop d"; do
      # shellcheck disable=SC2086
      run_one $pair
    done
    ;;
  *) echo "unknown function: $target" >&2; exit 2 ;;
esac

echo "done. 汇总见 lasatong/docs/spec/proof-log.md"
