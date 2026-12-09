#!/bin/bash
# 雙擊這個檔案就能啟動衡帳。第一次會比較久（要編譯）。
cd "$(dirname "$0")" || exit 1
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v cargo >/dev/null; then
  echo "找不到 Rust（cargo）。請先安裝：https://rustup.rs"; read -r -p "按 Enter 關閉"; exit 1
fi
if [ ! -f web/.output/public/index.html ]; then
  echo "第一次啟動：建置網頁介面…"
  if command -v pnpm >/dev/null; then (cd web && pnpm install && pnpm generate)
  elif command -v npm >/dev/null; then (cd web && npm install && npm run generate)
  else echo "找不到 Node.js，請先安裝：https://nodejs.org"; read -r -p "按 Enter 關閉"; exit 1; fi
  touch web/.output/public
fi
cargo run --release -p erp-server
