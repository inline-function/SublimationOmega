#!/usr/bin/env bash
# 全量 conformance 套件（383 例），流式落盘到 logs/，进度可见。
# Full conformance suite with streaming progress written under logs/.
#
# 用法 / usage:
#   scripts/run-conformance.sh          # 跑到结束或超时（默认 7200s）
#   scripts/run-conformance.sh 3600     # 自定义超时（秒）
#
# 退出码 / exit code: 0 = 全部通过；1 = 有失败或超时（看日志末尾）。
set -o pipefail

cd "$(dirname "$0")/.."
mkdir -p logs

timeout_s="${1:-7200}"
stamp="$(date +%Y%m%d-%H%M%S)"
log="logs/conformance-${stamp}.log"

echo "[run-conformance] start $(date -Is) timeout=${timeout_s}s log=$log" | tee -a "$log"

timeout "${timeout_s}" \
  cargo test -p subl-backend-js --test conformance --release -- --nocapture \
  >>"$log" 2>&1
code=$?

# 打印日志末尾以便直接看到失败或进度（日志本身保留全量）。
tail -25 "$log" >&2

if [ "$code" -eq 0 ]; then
  result="pass"
elif [ "$code" -eq 124 ]; then
  result="timeout(${timeout_s}s)"
else
  result="fail(code=$code)"
fi

# 已经跑完多少例 / how far the suite got.
done_count=$(grep -o '\[conformance\] [0-9]*/[0-9]* done' "$log" | tail -1 | grep -o '^[0-9]*' || true)

echo "[run-conformance] result=$result done=${done_count:-?} $(date -Is)" | tee -a "$log"
printf '| %s | conformance 全量 | %s | 完成 %s 例 | `%s` |\n' \
  "$(date +%Y-%m-%d\ %H:%M)" "$result" "${done_count:-?}" "$log" \
  >> lasatong/docs/spec/proof-log.md

[ "$code" -eq 0 ]
