# 接入其他前端：GPUI、ratatui 與 headless client

## 原則：共用 client runtime，不強行共用 Widget tree

egui、GPUI 與 ratatui 的繪製與版面模型不同。Miners 因此共用**連線生命週期、同步狀態機、操作語意與棋盤幾何**，不要求三種前端共用按鈕、卡片、Painter 或 Scene 型別。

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

建議套件分別放在 `crates/client-gpui`、`crates/client-tui`；目前 repository 提供的是共用核心與現有 egui adapter，尚未加入這兩個新套件。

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

## GPUI 接入要點

這裡是架構指南，不是假定某一版 GPUI API 的完整範例：

1. 在一個 GPUI Model/Entity 中擁有 `ClientRuntime`。
2. `connect` 的通知 closure 只排程一次 UI-thread wake／view notification；不要從 closure 直接寫 entity。
3. 在 UI thread 的定時器中，透過 entity update 呼叫 `poll` 並通知 view 重繪，週期不超過 `TICK_INTERVAL`。
4. render 時從 `state().snapshot` 產生 GPUI elements；分數排序、圓角、字體與主題可以使用 GPUI 原生風格。
5. 滑鼠事件將座標減去 board origin，再交給 `BoardLayout::index_at`；成功得到 index 後呼叫 `action`。
6. GPUI async runtime 可以存在，但內建的 client TCP 仍使用自己的 reader／writer threads，不要求 Tokio。

## ratatui 接入要點

ratatui 可以用固定短 tick，network callback 先用 `|| {}`：

```rust
loop {
    client.poll(std::time::Instant::now());
    terminal.draw(|frame| draw_miners(frame, client.state()))?;

    if crossterm::event::poll(std::time::Duration::from_millis(50))? {
        let event = crossterm::event::read()?;
        handle_terminal_event(&mut client, event);
    }
}
```

其中 `draw_miners` 與 `handle_terminal_event` 由 TUI 實作。50 ms tick 只是範例，重點是持續推進 `poll`，並維持 terminal input non-blocking。

TUI 的其他建議：

- 保留目前格子的 x／y 作為 view state；用 `cell_index` 做邊界轉換，方向鍵移動後再送 `action`。
- `F` 切換旗幟模式、`Enter` reveal／chord等快捷鍵屬於 frontend input adapter，不放入 protocol。
- `ClientState::pending` 可改用文字或底色表示等待 ACK；`ping_rtt`、`action_rtt` 可直接畫在 status line。
- terminal cell 不是正方形；可沿用 `BoardLayout` 的索引規則，但視覺寬高要由 TUI adapter 決定，不能假設一個字元的畫面寬高相同。

## 新前端驗收清單

- 建房、加入、開始、換隊、完成及再開新局。
- 同格快速操作不產生重複 pending；ACK 後清除，送出失敗也清除。
- 關閉並重連後 player id、team 與私有棋盤一致。
- revision gap 會 Resync，等待快照時不套用零散差量；斷線時不繼續 Ping。
- Shared／Race、不同人數隊伍、no-guess 失敗訊息與既有計分完全沿用 server 結果。
- 已完成或爆雷的 race team 不再送棋盤操作。
- 縮放／terminal resize 後 render 與 hit test 使用同一個 `BoardLayout`。
- callback 不跨 thread 修改 UI；terminal／window 關閉時呼叫 `leave` 並正常離開 event loop。
