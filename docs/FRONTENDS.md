# 四種前端與 headless client 接入

## 建置與啟動

所有前端都可與其他前端混合連到同一個 server，且各自獨立建置執行：

| Package | UI | 指令 |
| --- | --- | --- |
| `miners` | egui / eframe | `cargo run -p miners` |
| `miners-gpui` | GPUI 0.3 | `cargo run -p miners-gpui` |
| `miners-tui` | ratatui 0.30 / crossterm | `cargo run -p miners-tui` |
| `osu/Miners.Desktop` | osu!framework / .NET 10 | `nix-shell -p dotnet-sdk_10 --run 'dotnet run --project osu/Miners.Desktop/Miners.Desktop.csproj'` |
| `miners-client-core` | 無 UI 的共用 library | `cargo check -p miners-client-core` |

將 `-p` 改為 `cargo build -p <package>` 可只建置所需前端。需要 1.100 以上 Rust；桌面 Linux 相依套件請見 `flake.nix`，TUI 不依賴圖形視窗函式庫。

四種前端均提供建房完整設定、房碼加入、Lobby 分隊／FFA、主辦者開始、棋盤 reveal／插旗／chord、Shared／Race 計分板、狀態及 Ping／Action RTT、斷線重連與完成後再開局。私有 seed 與對手棋盤只由伺服器管理。

## 原則：共用 client runtime，不強行共用 Widget tree

egui、GPUI 與 ratatui 的繪製與版面模型不同。Miners 因此在三個 Rust 前端間共用**連線生命週期、同步狀態機、操作語意與棋盤幾何**，不要求三種前端共用按鈕、卡片、Painter 或 Scene 型別。osu!framework 是獨立 .NET adapter，實作相同的狀態語意與傳輸協定，但無法直接引用 Cargo library。

```text
┌──────────────┐  ┌──────────────┐  ┌──────────────┐
│ egui/eframe  │  │     GPUI     │  │ratatui/TUI   │
│ view adapter │  │ view adapter │  │ view adapter │
└──────┬───────┘  └──────┬───────┘  └──────┬───────┘
       └─────────────────┼─────────────────┘
                         ▼
               miners-client-core
       ClientRuntime + ClientState + geometry
                         │
                miners-protocol / TCP
                         ▼
                   miners-server
                         │
                    miners-core
```

`miners-client-core` 的正常建置不依賴 eframe、egui、GPUI、ratatui、Tokio 或視窗系統。Tokio 與 server 只用於它的整合測試。可用 `cargo check -p miners-client-core` 獨立驗證這個邊界。

## Crate 依賴

新 frontend 在自己的 `Cargo.toml` 加入：

```toml
[dependencies]
miners-client-core = { path = "../client-core" }
miners-core = { path = "../core" }
miners-protocol = { path = "../protocol" }
# 再加上 gpui，或 ratatui + terminal backend。
```

Repository 已提供三種可獨立選擇的 Rust 實作：`crates/client`（`miners`，egui）、`crates/gpui`（`miners-gpui`）與 `crates/tui`（`miners-tui`，ratatui）。`osu/Miners.Desktop` 則是第四種、獨立 .NET 10 專案。新增其他 headless adapter 時，也應遵循相同的依賴邊界。

## 共用 API

| 型別／方法 | 前端用途 |
| --- | --- |
| `ClientRuntime::connect` | 建房／加入；傳入泛用的非阻塞喚醒 callback |
| `ClientRuntime::reconnect` | 重用最後的房碼、玩家名稱與私有 session token |
| `ClientRuntime::poll` | drain network events，套用差量，推進 Ping／Resync timers |
| `ClientRuntime::send` | `Start`、`SetTeam`、`AddTeam`、`Restart` 等房間指令 |
| `ClientRuntime::action` | reveal／flag，共用同格 pending 去重、ACK 與失敗回滾 |
| `ClientRuntime::state` | 唯讀取得 `ClientState` 與 sanitized `RoomSnapshot` |
| `ClientState::can_interact_with_board` | 共用 offline、phase 與競速淘汰隊的操作資格判定 |
| `BoardLayout` | 等比縮放、格子原點與 board-relative hit test |
| `cell_index` | grid x／y 到線性 cell index，含邊界檢查 |

前端應只讀 `RoomSnapshot.cells`，不能期望取得尚未公開的地雷或 generation seed。所有棋局結果仍由 server 決定，前端不做樂觀翻格或計分。

## 最小事件流

以下流程刻意不含任何 UI 型別：

```rust
use std::time::Instant;
use miners_client_core::ClientRuntime;
use miners_core::{Action, GameConfig};
use miners_protocol::{ClientMessage, Connect};

let mut client = ClientRuntime::default();
client.connect(
    "127.0.0.1:7000",
    Connect::Create {
        player_name: "Player".into(),
        config: GameConfig::default(),
    },
    || {}, // 或通知 frontend event loop 醒來；不可在 callback 內操作 UI entity。
);

// 每次 frontend tick，以及收到 network wake-up 時執行：
client.poll(Instant::now());

if client.state().online {
    client.send(ClientMessage::Start);
}

// 將滑鼠／鍵盤操作交給同一個 pending／ACK 狀態機。
client.action(0, Action::Reveal { index: 0 }, Instant::now());

let snapshot = client.state().snapshot.as_ref();
```

正式 frontend 不應每次 tick 都重送 `Start`；上面只展示指令路徑。主辦者按鈕或 TUI 快捷鍵觸發時才送出。

呼叫端必須：

1. 只在同一個 frontend event-loop thread 擁有及修改 `ClientRuntime`。
2. 最多每隔 `TICK_INTERVAL`（500 ms）呼叫一次 `poll(Instant::now())`。
3. network callback 只做喚醒；不要在 socket thread 直接更新 GPUI entity、egui state 或 terminal buffer。
4. 畫面需要立即回應時，在收到通知後額外 poll，不必等下一個固定 tick。
5. `send`／`action` 後直接重讀 `client.state().status`；queue 拒絕時共用核心會處理 pending rollback。

## egui adapter 參考

現有實作位於 `crates/client/src`：

- `app.rs`：把按鈕及表單轉成 `Connect`／`ClientMessage`；network callback 只呼叫 `egui::Context::request_repaint`，每個 frame 開頭 poll。
- `board.rs`：把 egui `Pos2` 減去棋盤原點，轉成中性 `BoardPoint`；Painter、hover、顏色與捲動保留在 egui。
- `theme.rs`：egui `Visuals`、圓角 Frame 與按鈕，不進入共用核心。

## GPUI adapter

實作位於 `crates/gpui/src`，使用 GPUI 0.3.0 的 `gpui`、`gpui_platform`：

- `app.rs` 實作表單、Lobby、計分板、鍵盤及 command adapter。左上角 theme 按鈕切換深／淺色，Help 顯示規則。
- `board.rs` 使用單一 canvas，避免 100×100 版面上建立大量按鈕。左鍵 reveal／chord，右鍵 flag，F 切換左鍵插旗模式；amber 邊框代表 pending ACK。
- 表單欄位用 Tab／Shift+Tab 移動、Backspace 刪除、Ctrl/Cmd+V 貼上，Escape 離開欄位；點選按鈕即可執行動作。
- `MinersView` 在 UI thread 擁有 `ClientRuntime`；socket callback 只以 `async_channel` 通知前景 task poll，另有 500ms timer 推進 Ping／Resync，不跨 thread 修改 entity。
- canvas 記錄實際 bounds；`fitted_board` 同時服務繪圖與 hit testing，並將視窗座標減去相同棋盤原點，再交給 `BoardLayout`。
- 再開局使用前端保留的最後請求 seed 前進，不能直接前進 snapshot 中已遮除為 0 的 seed。

## ratatui adapter

實作位於 `crates/tui/src`。啟動後依畫面底下的快捷鍵操作，設定畫面可編輯完整建房參數；Lobby 提供分隊、加隊伍、FFA、開始，對局提供游標、分數板及重連／再開局指令。

- 一般操作：F1／? 開 Help，q 離開確認、d 斷線確認、Ctrl-C 立即離開；Lobby 與棋盤可用方向鍵或 hjkl。
- 連線頁：Tab／方向鍵移動，文字欄有完整 UTF-8 編輯與貼上；F5 建房、F6 加入、F7 重連、Alt-N 新 seed、Esc 取消連線。
- Lobby：t 換自己的隊伍，左右鍵換選定玩家隊伍；host 用 a 新增隊伍、f 切換 FFA、s 開始。
- 棋盤：Enter／Space reveal（或 flag mode 時插旗），f 插旗、c chord、m 切換 flag mode、v 切換 fit／pan；左右滑鼠鍵也支援 reveal／flag。PageUp／PageDown 翻頁，Home／End 移到列首尾，Ctrl-Home／Ctrl-End 移到整個棋盤首尾；完成後 host 按 r 再開局。
- 命令與授權失敗由共用 status 顯示，不會自行推測遊戲結果。network callback 透過 channel 喚醒 event loop；固定 50 ms tick 保證不超過 `TICK_INTERVAL` 就 poll 一次，不會一直等待鍵盤。
- 以 `cell_index` 將游標轉成 row-major index；terminal 版面負責 glyph 寬高與 clipping，不能假定一個字元是正方形。
- full snapshot 或尺寸改變後 clamp 游標；可在小視窗捲到所選格，不以超出 snapshot 的舊座標送操作。
- terminal guard 負責離開 alternate screen、還原 raw mode 與顯示游標；退出時呼叫 `leave`，panic 與一般錯誤都不能留下損壞的 terminal。

## osu!framework adapter

實作位於 `osu/Miners.Desktop`。使用語言原生 drawable，不以模擬另一個 UI 的方式重繪既有 egui：首頁包含斜切選單、圓形主按鈕與動畫，另外還有完整連線設定、Lobby、棋盤及即時計分板。操作、設定與網路語意請見 [osu README](../osu/README.md)。

- `MinersGame.Update` 只在 UI thread 呼叫 `MinersClient.Poll()`；沒有 socket 對 Drawable 的跨 thread callback。
- `Networking/Postcard.cs` 對應 protocol v2 的 ULEB128、signed zigzag、enum variant、Option、Vec、UTF-8 與 bounded frame；不是 JSON 相容層。
- `Networking/MinersClient.cs` 複製共用 client 的 revision-gap／Resync、pending/ACK、同格去重、Ping 及 reconnect 行為。
- Rust 協定的欄位或 variant 順序有 breaking change 時，需提高版本並同步修改 C# models／codec。
- 棋盤與 hit test 都在同一個 osu `grid` 座標空間等比縮放；黃色邊框為 pending ACK，畫面不做本地翻格或計分。

## 新前端驗收清單

- 建房、加入、開始、換隊、完成及再開新局。
- 同格快速操作不產生重複 pending；ACK 後清除，送出失敗也清除。
- 關閉並重連後 player id、team 與私有棋盤一致。
- revision gap 會 Resync，等待快照時不套用零散差量；斷線時不繼續 Ping。
- Shared／Race、不同人數隊伍、no-guess 失敗訊息與既有計分完全沿用 server 結果。
- 已完成或爆雷的 race team 不再送棋盤操作。
- 縮放／terminal resize 後 render 與 hit test 使用同一個 `BoardLayout`。
- callback 不跨 thread 修改 UI；terminal／window 關閉時呼叫 `leave` 並正常離開 event loop。
