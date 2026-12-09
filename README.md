# 衡帳 Heng Ledger（本機開源會計 ERP）

單機使用的複式簿記會計系統。Rust（axum + sqlx + SQLite）後端內嵌 Nuxt SPA，
執行後只綁定 `127.0.0.1` 並自動開啟瀏覽器。之後會再包成 Tauri 桌面版。

## 架構

```
crates/
  core/              會計核心：科目、傳票驗證與過帳、期間關帳、period_balances 快照（不依賴傳輸層）
  module-api/        產業模組介面：模組只產生傳票草稿，由核心過帳
  industry-trading/  買賣業模組：進銷存、統一發票、401
  industry-services/ 服務業模組：專案、工時請款、專案成本與損益
  industry-restaurant/ 餐飲業模組：日結營收、菜單食譜扣料、食材成本率、刷卡與外送撥款
  industry-manufacturing/ 製造業模組：BOM、工單領料報工完工、分批成本、製造費用分攤
  industry-construction/ 營建業模組：工程預算、估驗計價、保留款、完工比例法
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
- M4 服務業模組：服務項目與費率、客戶專案（自動建立「專案」分析維度）、工時紀錄、依工時請款開票（產生應收與傳票）、
  專案直接成本（外包、材料、其他；現金或賒帳）、專案損益（`crates/industry-services/tests/m4_acceptance.rs`）。
  核心程式碼沒有任何修改，可以這樣驗證：`git diff <M3 commit> -- crates/core crates/module-api` 沒有輸出。

- M5 餐飲業模組：食材進貨（含市場無發票採購）、菜單與食譜、日結營收（含稅售價拆稅、現金／信用卡／行動支付／外送平台）、
  依食譜扣料結轉食材成本、盤點盤盈虧、刷卡與外送撥款（手續費入帳）、食材成本率與品項分析、營業稅彙總、
  一般營業人與小規模營業人兩種模式（`crates/industry-restaurant/tests/m5_restaurant.rs`）
- M5 製造業模組：原料與製成品、物料清單（BOM）、原料進貨、生產工單（依 BOM 領料、報工、完工入庫結案）、分批成本、
  直接人工與製造費用依工時以預定分攤率計入在製品（實際費用照常記帳，差額為多／少分攤）、標準成本與實際成本差異、
  產品銷貨與銷貨成本、盤點、原料／在製品／製成品與總帳核對、營業稅彙總（`crates/industry-manufacturing/tests/m5_manufacturing.rs`）
- M5 營建業模組：工程合約（業主、合約總價、保留款比例）與分類預算、追加減帳與預估修正紀錄、工程成本（材料、外包、人工、機具、其他，
  可對下包保留款，分錄標上專案維度）、估驗計價（扣業主保留款、產生應收）、保留款請回與支付、完工比例法（成本比例）認列收入、
  合約資產與合約負債依工程互抵、虧損性合約立即認列、完工結案、工程損益總表與營業稅彙總（`crates/industry-construction/tests/m5_construction.rs`）
- 開帳精靈（`/setup`）：新公司開始使用的流程。設定公司與開帳基準日 → 匯入科目、客戶廠商、商品（Excel／CSV，CSV 支援 UTF-8 與 Big5）
  → 逐筆輸入期初未收未付帳款（之後可正常收付款沖帳）→ 買賣業期初庫存（不列入 401）→ 期初試算表核對並完成開帳。
  有明細的科目（應收、應付、庫存）金額由明細決定，對方科目先記「3900 開帳過渡」，完成時必須歸零。
  期初應收應付的帳齡照原到期日計算，已逾期的帳款在帳齡表會直接落在逾期區間（`crates/core/tests/opening.rs`、`crates/industry-trading/tests/opening.rs`）。
- 多帳本（多公司）：點側欄左下角的公司名稱可以看到所有帳本、切換或建立新公司的空白帳本。
  每家公司是資料夾裡一個獨立的 `.db` 檔，切換時伺服器自動重新啟動；目前使用哪一本記在同資料夾的 `active-book` 檔。
  不在使用中的帳本可以刪除（輸入公司名稱確認），檔案會搬到同資料夾的 `deleted-books/`，不會真的刪掉。
- 營業稅 401：買賣業、服務業、製造業、營建業都有「營業稅 401」頁面，共用 `erp_module_api::vat401` 產生申報彙總與媒體檔，
  服務業的請款發票、營建業的估驗發票都會列入。

首頁可以一鍵載入範例帳試用。到「設定 → 產業模組」選擇買賣業後，側欄會出現進銷貨、商品庫存、401 申報；
選擇服務業則出現專案與損益、工時與請款。切換模組不會刪除任何資料。

### 產業模組怎麼寫

實作 `erp_module_api::IndustryModule`：宣告自己的資料表 migration、追加科目與科目角色、側欄選單，以及 `handle` 指令。
寫帳只能透過 `ModuleContext` 提供的核心服務（`post_in_tx`、應收應付），HTTP 路由 `/api/m/{模組}/{指令}` 由伺服器統一轉呼叫。
前端頁面放在 `web/app/pages/m/{模組}/`。

### 已知限制

- 庫存計價採移動加權平均；不能補登比商品最後異動日更早的單據。數量為整數。
- 401 媒體檔欄位依財政部媒體申報格式整理，正式申報前請用財政部申報軟體檢核。二聯式（32）發票的金額處理尚未特別處理。
- 餐飲業：日結依食譜扣料，實際用量多於食譜時帳上數量會暫時為負，盤點後調整；營業稅只提供彙總金額，
  發票明細由電子發票平台申報，不產生 401 媒體檔。
- 製造業：工單完工時一次結案，全部成本由良品吸收（報廢成本不另列）；不支援部分完工、退料、半成品多階 BOM 與委外加工；
  不允許負庫存。
- 營建業：收入只支援成本比例法；賒帳成本與估驗收入的應收應付分錄沒有專案維度（同服務業）；合約資產與負債只在執行認列時互抵，
  月底關帳前請先執行「認列所有施工中工程」。
- 服務業：請款產生的收入分錄（由核心應收應付建立）沒有標上專案維度，賒帳成本也一樣，所以完整的專案損益請看模組的「專案損益」；
  核心損益表依專案篩選只會包含現金支付的專案成本。
- 科目範本依商業會計項目表編排的精簡版，正式使用前請會計師確認。

## 需求

- Rust 1.80 以上（`rustup`）
- Node.js 20 以上與 pnpm

## 建置與執行

最簡單的方式：在 Finder 雙擊專案資料夾裡的 `啟動衡帳.command`。第一次會自動建置網頁介面並編譯（幾分鐘），之後幾秒就啟動。

Windows：解壓 `衡帳-Windows.zip`，雙擊 `啟動衡帳.bat`（或直接雙擊 `HengLedger.exe`），不需要安裝 Rust 或 Node.js。
資料存在 `%APPDATA%\erp-accounting\`。要自己從原始碼編譯，雙擊專案裡的 `啟動衡帳-Windows.bat`（需要 Rust 與 Node.js）。

Windows 版可在 Linux 交叉編譯：

```bash
rustup target add x86_64-pc-windows-gnu   # 另需 mingw-w64
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc cargo build --release --target x86_64-pc-windows-gnu -p erp-server
```

手動方式：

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

- 金額單位：元或分（目前以分儲存，改 `crates/core/src/money.rs` 與 `web/app/composables/useApi.ts` 的 `MINOR_UNIT_SCALE`）

## 授權

本專案採 MIT 或 Apache-2.0 雙授權，使用者可任選其一：

- [MIT](LICENSE-MIT)
- [Apache-2.0](LICENSE-APACHE)

除非另有聲明，您有意提交到本專案的貢獻，依 Apache-2.0 的定義，都以上述雙授權發布，不附加其他條款。
