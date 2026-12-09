@echo off
chcp 65001 >nul
cd /d "%~dp0"
title 衡帳 HENG LEDGER
if exist "HengLedger.exe" (
  echo 正在啟動衡帳，瀏覽器會自動打開。使用時請不要關閉這個視窗。
  HengLedger.exe
  goto :end
)
where cargo >nul 2>nul
if errorlevel 1 (
  echo 找不到 HengLedger.exe，也找不到 Rust。請把 HengLedger.exe 放在這個資料夾，或先安裝 Rust：https://rustup.rs
  goto :end
)
if not exist "web\.output\public\index.html" (
  echo 第一次啟動：建置網頁介面...
  pushd web
  call npm install && call npm run generate
  popd
)
echo 正在編譯並啟動衡帳，第一次會比較久。使用時請不要關閉這個視窗。
cargo run --release -p erp-server
:end
pause
