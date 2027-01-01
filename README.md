# cert-gen

免安裝、離線可用的 **Windows 可攜式活動證書批次產生器**。

## 功能特色

- **拖放定位**：直接在證書預覽圖上拖曳姓名位置，並以相對比例（`0.0`–`1.0`）儲存，確保不同解析度與 Windows 100%/125%/150% DPI 縮放比例下輸出位置一致。
- **多元名單匯入**：支援直接從 Excel 複製貼上（每行一個姓名，避免 Big5/UTF-8 亂碼問題），也支援直接讀取 `.xlsx` 檔案。
- **中英混排自動縮字**：可設定文字最大寬度比例，過長姓名會自動縮小字體以置中顯示，避免超出證書邊界。
- **雙重輸出模式**：
  - **合併多頁 PDF**（300 DPI，方便一次送印）
  - **個別 PNG 壓縮檔（ZIP）**（以 `001_姓名.png` 格式命名，避免同名覆蓋並自動清理 Windows 非法檔名字元）
- **可攜式設定檔**：所有偏好設定會儲存在執行檔旁的 `config.json`。

## 開發與測試

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## 發行建置（Windows x86_64）

```bash
cargo build --release --locked
```

建置完成後，可攜式執行檔位於 `target/release/cert-gen.exe`。
