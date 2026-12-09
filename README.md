# 會計 ERP（本機開源）

單機使用的複式簿記會計系統。Rust（axum + sqlx + SQLite）後端內嵌 Nuxt SPA，
執行後只綁定 `127.0.0.1` 並自動開啟瀏覽器。之後會再包成 Tauri 桌面版。

## 架構

```
crates/
  core/              會計核心：科目、傳票驗證與過帳、期間關帳、period_balances 快照（不依賴傳輸層）
  module-api/        產業模組介面：模組只產生傳票草稿，由核心過帳
  industry-trading/  買賣業模組（M1 示範：含稅現金銷貨）
  server/            本機網頁伺服器（binary 名稱 erp）
web/                 Nuxt 4 SPA（ssr: false）
```

會計規則同時在 Rust 與 SQLite trigger 兩層把關：已過帳傳票不能改或刪、已關帳期間不能寫入也不能重新開啟、
快照與稽核紀錄只能新增。

## 目前進度

- M1 會計核心：台灣科目範本、傳票草稿與過帳、沖銷、分析維度、自訂欄位、稽核紀錄（`crates/core/tests/m1_acceptance.rs`）
- M2 報表與關帳：試算表、總分類帳、明細分類帳、資產負債表、損益表（可依維度篩選）、月關帳、年度損益結轉、備份還原、匯出 Excel／CSV。
  用 `crates/core/samples/sample-2025.json` 一整年範例帳對帳，手算結果寫在 `crates/core/tests/m2_acceptance.rs`

- M3 買賣業模組（MVP）：模組介面與動態選單、商品、進貨、銷貨、進貨退出、銷貨退回、移動加權平均庫存、
  應收應付與收付款、統一發票註記、401 申報資料與媒體檔（`crates/industry-trading/tests/m3_acceptance.rs`）

首頁可以一鍵載入範例帳試用。到「設定 → 產業模組」選擇買賣業後，側欄會出現進銷貨、商品庫存、401 申報。

### 產業模組怎麼寫

實作 `erp_module_api::IndustryModule`：宣告自己的資料表 migration、追加科目與科目角色、側欄選單，以及 `handle` 指令。
寫帳只能透過 `ModuleContext` 提供的核心服務（`post_in_tx`、應收應付），HTTP 路由 `/api/m/{模組}/{指令}` 由伺服器統一轉呼叫。
前端頁面放在 `web/app/pages/m/{模組}/`。

### 已知限制

- 庫存計價採移動加權平均；不能補登比商品最後異動日更早的單據。數量為整數。
- 401 媒體檔欄位依財政部媒體申報格式整理，正式申報前請用財政部申報軟體檢核。二聯式（32）發票的金額處理尚未特別處理。
- 科目範本依商業會計項目表編排的精簡版，正式使用前請會計師確認。

## 需求

- Rust 1.80 以上（`rustup`）
- Node.js 20 以上與 pnpm

## 建置與執行

```bash
cd web && pnpm install && pnpm generate && cd ..
cargo run --release -p erp-server
```

程式會印出含一次性 token 的網址並自動開啟瀏覽器。資料庫預設在
`~/Library/Application Support/erp-accounting/ledger.db`（macOS）。

環境變數：

| 變數 | 用途 |
| --- | --- |
| `ERP_DB` | 指定資料庫檔案路徑 |
| `ERP_PORT` | 固定連接埠（預設隨機） |
| `ERP_NO_BROWSER` | 設定後不自動開啟瀏覽器 |

## 開發

```bash
ERP_PORT=3917 cargo run -p erp-server   # 終端機 1
cd web && pnpm dev                        # 終端機 2，/api 會代理到 3917
cargo test                                # 後端測試
```

開發模式下請先用終端機 1 印出的網址開一次（換取 cookie），再改開 Nuxt dev server。

## 安全

- 只監聽 `127.0.0.1`，區網連不到。
- 每次啟動產生新 token，換成 `HttpOnly; SameSite=Strict` cookie。
- 檢查 `Host` 標頭，防止 DNS rebinding。

## 待決事項

- 授權：MIT/Apache-2.0 或 AGPL-3.0（目前未授權）
- 金額單位：元或分（目前以分儲存，改 `crates/core/src/money.rs` 與 `web/app/composables/useApi.ts` 的 `MINOR_UNIT_SCALE`）
