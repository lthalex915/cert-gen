# cert-gen

免安裝、離線可用的 **Windows 與 macOS 可攜式活動證書批次產生器**。

## 功能特色

- **跨平台專案互通（`.certproj`）**：Windows 與 macOS 可互相開啟同一份 `.certproj` 專案檔。儲存在專案資料夾內的底圖與輸出路徑會自動以相對路徑（`/`）記錄；若專案移至另一台電腦或作業系統，字型會自動切換至該系統內建繁體中文字型，且若原絕對路徑不存在也會自動尋找專案資料夾內的同名底圖檔。
- **拖放定位**：直接在證書預覽圖上拖曳姓名位置，並以相對比例（`0.0`–`1.0`）儲存，確保不同解析度與 Windows/macOS DPI 縮放比例下輸出位置一致。
- **多元名單匯入**：支援直接從 Excel 複製貼上（每行一個姓名，避免 Big5/UTF-8 亂碼問題），也支援直接讀取 `.xlsx` 檔案。
- **中英混排自動縮字**：可設定文字最大寬度比例，過長姓名會自動縮小字體以置中顯示，避免超出證書邊界。
- **雙重輸出模式**：
  - **合併多頁 PDF**（300 DPI，方便一次送印）
  - **個別 PNG 壓縮檔（ZIP）**（以 `001_姓名.png` 格式命名，避免同名覆蓋並自動清理 Windows 非法檔名字元）
- **可攜式設定檔**：偏好設定與預設 `output/` 資料夾會儲存在執行檔旁（macOS `.app` 則儲存在 `cert-gen.app` 所在的資料夾旁）。

## 下載與使用

- **Windows（x64）**：解壓縮 `cert-gen-<tag>-windows-x64.zip` 或直接執行 `cert-gen-<tag>-windows-x64.exe`。
- **macOS（Universal：Apple Silicon + Intel）**：解壓縮 `cert-gen-<tag>-macos-universal.zip`，將 `cert-gen.app` 放在任意資料夾或隨身碟即可執行。
  - 若首次開啟時 macOS 顯示「無法驗證開發者」，請按住 `Control` 鍵點擊 `cert-gen.app` 選擇「打開」，或在終端機執行：
    ```bash
    xattr -cr cert-gen.app
    ```

## 開發與測試

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## 發行建置

- **Windows x86_64**：
  ```bash
  cargo build --release --locked
  ```
  執行檔位於 `target/release/cert-gen.exe`。

- **macOS Universal（Apple Silicon + Intel）**：
  ```bash
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  cargo build --release --locked --target aarch64-apple-darwin
  cargo build --release --locked --target x86_64-apple-darwin
  ```
  推送 `v*.*.*` 標籤後，GitHub Actions 會自動建置 Windows `.exe`/`.zip` 與 macOS Universal `.app` 壓縮檔並發布 Release。
