# Miners

多人競技 Minesweeper，提供 **egui/eframe、GPUI、osu!framework 桌面與 ratatui 終端機前端**，並以不依賴 UI 框架的 `miners-client-core` 共用連線與同步。由獨立伺服器裁定棋盤與計分，支援任意玩家自由組成任意隊伍，不會自動平衡人數。

## 功能

- 任意分隊：FFA、`n vs n`、`2v2v3`、甚至每隊人數都不同。
- 多房間、6 字元房碼、主辦者換隊／新增隊伍、玩家自行換隊。
- **共享計分模式**：同一張棋盤即時競技、隊伍計分與並列勝利。
- **隊伍競速模式**：每個有人隊伍都有獨立棋盤與完全相同的地雷；隊友共同操作自己隊伍的棋盤。
- 競速採共同安全中心開局，跨隊每個安全座標的首開者有額外加分，完成者另有 3BV/s 速度獎勵。
- 競速依完成順序排名；爆雷隊伍排最後，越早爆雷名次越後。
- 可重現 **no-guess** 生成：只接受數字約束與子集推理可完整解開的棋盤，失敗會明確報錯。
- 斷線身分重連、再開新局；共享與競速模式都保留原有低延遲同步。
- 共享模式首次有效 reveal 保證安全；兩種模式都有空白連鎖、插旗、數字 chord。
- macOS 風格圓角介面、系統藍 accent、深／淺色主題、隨視窗等比縮放的棋盤、旗幟模式、即時 Ping 與操作 RTT。
- 獨立 osu!framework 前端提供 lazer 風格的粉紫斜切選單、動畫主頁、連線設定、Lobby 與即時棋盤／計分板。
- TCP `TCP_NODELAY` + compact binary protocol；只同步變更的格子與隊伍分數。
- 完整 revision 檢查、差量 gap 偵測與全快照重新同步。
- 伺服器不傳送私有 generation seed 或尚未公開的地雷位置。

## 快速開始

### NixOS / Nix flakes（已鎖定工具鏈）

```bash
nix develop
cargo build --release --locked
```

### 一般 Rust 環境

安裝 Rust **1.100 或更新版本**（GPUI 0.3.0 使用到此版本穩定的標準函式庫 API），以及桌面 UI 在您的平台所需的視窗／圖形開發函式庫，再執行：

```bash
cargo build --release --locked
```

Linux 若缺少套件，常見相依包含 `pkg-config`、X11/Wayland、`libxkbcommon`、Fontconfig、OpenGL 開發檔與 Vulkan loader。`flake.nix` 是可重現的完整範例；只建 `miners-tui` 時不需要這些視窗系統套件。

### 啟動伺服器

同一台電腦試玩：

```bash
cargo run --release -p miners-server
# 預設監聽 127.0.0.1:7000
```

區域網路多人：

```bash
cargo run --release -p miners-server -- --bind 0.0.0.0:7000
```

請在防火牆允許 **TCP 7000**。其他玩家要使用主機的 LAN IP，不能使用各自電腦的 `127.0.0.1`。

### 選擇並啟動前端

每個玩家可獨立選擇桌面的 egui、GPUI、osu!framework，或終端機的 ratatui；四種前端連往同一個 server，不需要同時建置：

```bash
cargo run --release -p miners        # 既有 egui / eframe GUI
cargo run --release -p miners-gpui   # GPUI GUI
cargo run --release -p miners-tui    # ratatui TUI
nix-shell -p dotnet-sdk_10 --run 'dotnet run --project osu/Miners.Desktop/Miners.Desktop.csproj' # osu!framework GUI
```

osu!framework 前端採獨立 C#/.NET 10 專案，其 lazer 風格介面與啟動需求另見 [osu README](osu/README.md)。

Rust 前端的獨立建置指令為 `cargo build -p miners`、`cargo build -p miners-gpui` 與 `cargo build -p miners-tui`；C# 前端可用 `dotnet build osu/Miners.Desktop/Miners.Desktop.csproj`。前端 instructions 與快速鍵請見 [前端文件](docs/FRONTENDS.md)。

1. 輸入玩家名稱與伺服器位址。
2. 第一位玩家按 **Create room**，其他人輸入房碼再按 **Join room**。
3. 主辦者新增隊伍，玩家自行換隊；主辦者也可代為調整，或按 **One player per team (FFA)**。
4. 主辦者按 **START ROUND**。
5. 回合結束後，主辦者可按 **NEW ROUND** 保留玩家與分隊再開一局。

## 遊戲模式與 no-guess

建房時在 **New room board settings** 選擇：

- **Shared board (score attack)**：所有玩家操作同一張棋盤，沿用原有計分與最高分勝利規則。
- **Team race (identical mines)**：伺服器只為有玩家的隊伍建立棋盤，隊友共享該隊進度，其他隊伍看不到這個棋盤的操作差量。每隊自動翻開相同中心格及其空白展開；這部分不給任何隊伍分數，並保留首次安全條件。之後每個安全座標由全場最先翻開的隊伍取得額外 `+1`，其他隊翻開同一格仍只有基本分。第一名完成後其他人繼續，直到所有參賽隊伍完成或爆雷。
- **No-guess boards**：可與任模式搭配。生成器對決定性 seed 最多嘗試 128 個配置，候選圖必須能僅靠已翻開數字的基本約束與集合子集推理解完；試不出來會在開局／首次有效 reveal 顯示錯誤，不會改成普通隨機圖。大地圖或高雷密度可能需要較多生成時間，也可能需要換 seed 或降低雷數。

競速排名只看結果與先後，不看分數：先完成者在前；其後依爆雷時間由晚到早排列，因此最早爆雷者排最後。踩到第一顆雷後該隊棋盤立即停止操作；若沒有任何隊伍完成，就沒有解題勝者。回合結束後計分板會顯示完整名次。

## 操作與計分

| 操作 | 效果 |
| --- | --- |
| 左鍵隱藏格 | reveal |
| 右鍵隱藏／已插旗格 | 插旗／取消旗幟 |
| 左鍵已翻開的數字 | 周圍旗數等於數字時 chord |
| Flag mode | 讓左鍵也執行插旗，適合觸控或單鍵滑鼠 |
| 調整視窗／計分板寬度 | 棋盤自動等比縮放以填滿可用遊戲區域 |

計分以**隊伍**累計：

- 翻開安全格：每格 `+1`。
- 競速首開獎勵：每個安全座標全場只有最先翻開的隊伍額外 `+1`，空白連鎖與 chord 逐格計算；共同安全開場不參與。
- 翻開地雷：`−5`，地雷保持已翻開。
- 回合結束時：正確旗幟每面 `+10`，錯誤旗幟每面 `−2`。翻完所有安全格時，自動翻開的未插旗地雷也每顆 `+10`，由完成該盤的隊伍獲得；爆雷展開的地雷不給此獎勵。
- 競速完成獎勵：未爆雷並翻完安全格的隊伍額外獲得 `round(3BV × 3BV/s)`。`3BV` 是棋盤的標準最小點擊數（每個空白連通區域算 1，其餘未涵蓋的安全格各算 1），`3BV/s = 3BV ÷ 完成秒數`；秒數由伺服器從本局開始算到該隊完成。獎勵在完成時只結算一次，爆雷沒有速度獎勵。
- 翻開所有安全格才完成棋盤；標完所有地雷不會提前完成，剩餘安全格仍可 reveal／chord。
- 共享模式由最高分隊伍獲勝，同分可並列，負分也可能成為最高分；競速則依前述完賽／爆雷順序排名。

琥珀色邊框代表操作已送出但尚未收到伺服器 ACK；最終結果一律由伺服器決定。

## 文件

- [架構與低延遲同步設計](docs/ARCHITECTURE.md)
- [egui／GPUI／ratatui 前端操作與接入指南](docs/FRONTENDS.md)
- [Wire protocol v2](docs/PROTOCOL.md)
- [自動／手動測試與驗收](docs/TESTING.md)

## 開發與檢查

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo run -p miners-protocol --example size
```

`scripts/check.sh` 會依序執行格式、clippy 與全部測試。CI 設定位於 `.github/workflows/ci.yml`。

## 專案結構

```text
crates/
  core/       # 唯一權威規則、私有棋盤、任意分隊與計分
  protocol/   # 版本化訊息、4-byte framing、同步／非同步 codec
  server/     # Tokio 多房間 actor、TCP、有界廣播與重連
  client-core/ # 無 UI 依賴的 client runtime、socket、差量同步與棋盤幾何
  client/     # egui/eframe adapter、Painter、主題與原生啟動器
  gpui/       # GPUI adapter、單一棋盤 canvas 與深淺色主題
  tui/        # ratatui adapter、鍵盤指令、棋盤游標與 terminal 還原
osu/          # 獨立 .NET 10 / osu!framework adapter 與 postcard v2 codec
docs/         # 架構、協定與測試文件
```

## 限制與安全邊界

- 房間與分數只存在伺服器記憶體；最後一人離線後保留 30 秒供重連，之後刪除。重啟伺服器會失去所有房間。
- 新玩家只能在 Lobby 加入；遊戲中可憑原 session token 重連既有身分。
- 每個棋盤最多 10,000 格、寬高各 2–100；競速模式的私有棋盤記憶體會隨參賽隊數增加。frame 上限 4 MiB；全伺服器最多 4,096 個同時連線。
- 原始 TCP **沒有 TLS**；session token 不是帳號密碼。公網使用建議放在 WireGuard/Tailscale 等信任網路後，勿直接暴露給不受信任的使用者。
- 伺服器權威可防止竄改分數與直接讀取隱藏棋盤，但不能防止玩家使用視覺輔助、自動輸入或伺服器管理者作弊。

## 授權

Copyright (C) 2026 Young-TW

本專案以 [GNU Affero General Public License v3.0](LICENSE) 授權（SPDX：`AGPL-3.0-only`）。使用、修改、散布與網路提供服務時，請遵守授權全文；本專案不提供任何擔保。
