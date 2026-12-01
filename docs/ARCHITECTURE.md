# 架構與同步設計

## 設計目標

1. **同一張棋盤、單一事實來源**：只有房間 actor 能改變棋盤與比分。
2. **任何隊形都是資料，不是特殊模式**：FFA、`2v2`、`2v2v3` 共用同一套 `Player.team -> Team.id` 邏輯。
3. **操作立即送、差量立即回**：不使用固定遊戲 tick，也不週期重送整張棋盤。
4. **慢客戶端不能阻塞房間**：每個連線都有獨立 I/O task 與有界輸出 queue。
5. **隱藏棋盤不可由同步資料重算**：私有棋盤與 seed 不離開核心／伺服器。

## Crate 邊界

```text
┌──────────────┐         miners-core          ┌──────────────┐
│ miners GUI   │─────────────────────────────▶│ authoritative │
│ eframe       │                              │ Match + Board │
│ net threads  │──┐                       ┌──▶│ team scoring  │
└──────────────┘  │                       │   └──────┬───────┘
                  │  miners-protocol      │          │
                  └───────▲───────────────┘          │
                          │ postcard + TCP           │
                   ┌──────┴───────┐                  │
                   │ miners-server│──────────────────┘
                   │ room actors  │
                   └──────────────┘
```

- `miners-core`：無 GUI、無 socket。`Board` 保有私有地雷，`Match` 處理 roster、隊伍、revision、勝負。
- `miners-protocol`：雙方共用的型別與 bounded frame codec，避免 wire format 各自漂移。
- `miners-server`：短時間鎖住的房間 registry，加上每房間一個 actor。
- `miners` / `miners_client`：egui 畫面、原生 socket reader/writer、client state machine。

## 一次操作的時序

```text
Client A             Network              Room actor             Client B
   │ left click          │                     │                     │
   │ Action(id=42,cell) ─▶│────────────────────▶│                     │
   │ yellow outline      │                     │ validate + mutate   │
   │                     │                     │ revision N -> N+1   │
   │                     │◀──── Update(N+1) ───┤──── Update(N+1) ───▶│
   │◀────────────────────┤──── ActionAck(42) ──┤                     │
   │ remove outline      │                     │                     │
```

- reveal/chord 的一次空白連鎖是**一個原子差量**，不是每格一封封包。
- 同格無效競爭操作不改 revision，只回 ACK，不重送棋盤。
- flag 在暫留階段只畫黃色外框，不偽造已確定的旗幟；收到差量才改 authoritative view。
- ACK 與 Ping 分開量測：操作 RTT 反映房間裁定路徑，Ping RTT 反映一般連線狀態。

## Revision 與恢復

- 房間每次有效 roster、棋盤或計分變更，revision 恰好加一。
- `Welcome` 與 `State` 帶完整 sanitized `RoomSnapshot`。
- `Update` 帶原子棋盤差量與受影響隊伍分數；`Roster` 只帶玩家／隊伍資料。
- 客戶端對 `current + 1` 以外的較新 revision 發出**一次** `Resync`，等待完整快照期間不套用零散差量。本機送出失敗會立即解除 single-flight；已送出但未收到快照時，2 秒後重送。
- 同一批剪除多個慢連線是一個原子 roster 變更，只增加一次 revision，避免健康客戶端承擔人為 gap。
- ≤ current 的封包視為重複／陳舊，忽略其狀態內容。host 位址資訊仍可更新。
- 開始新局與重新整理都以完整 `State` 重設差量基準。

可靠 TCP 正常不會漏封包；gap 檢查保護程式缺陷、狀態重置與未來傳輸實作，並提供明確恢復路徑而非靜默拿錯誤狀態繼續玩。

## 低延遲與背壓

- 客戶端與伺服器都設定 `TCP_NODELAY`，每次 `write_all` 後立即 `flush`。
- GUI thread 不做 DNS、connect、read 或 write；網路分為專用 reader／writer threads。
- 封包進入 GUI event queue 時立即 `egui::Context::request_repaint`，不等 500 ms 保活重繪。
- Server accept/per-connection I/O 分離；房間 actor 不 await socket。
- 每個 server outbound queue 是 256 messages。廣播與單目標 `State`／ACK／Error／Pong 的 `try_send` 失敗都會立即剪除慢連線並通知其他玩家，不會在房間 actor 上等候 socket。
- Client GUI 的 outbound queue 也有界； pending action 限制 64 且同格去重。
- 棋盤用單一 egui canvas 與 grid lines，不建立一個 widget per hidden cell。
- Release 啟用 thin LTO、單 codegen unit，保留正確性同時優化 runtime throughput。

## 棋盤與反資料洩漏

- 第一次有效 reveal 才生成地雷。空間足夠時，第一格與相鄰格都安全；極高密度時至少第一格安全。
- `RoomSnapshot.cells` 只輸出公開狀態。Hidden／Flagged 且回合未結束時，`mine=false`，數字為 0。
- 回合結束後才公開尚未揭示的地雷，且把這些格納入最後一個差量。
- `RoomSnapshot.config.seed` 固定遮除成 0。
- Client 提供的 seed 只作為 entropy；Server 創房與新局時加入 OS random secret salt，因此主辦者也無法依靠自選 seed 重算棋盤。
- Core 的 deterministic seeded board 僅用於規則測試與伺服器私有狀態。

## 房間生命週期

- 建立時分配不含 `0/1/I/O` 的 6 字元房碼。
- Registry `Mutex` 只用於短查找／插入／刪除，不跨越遊戲或 socket await。
- 隨機 64-bit session token 對應玩家身分；有效 token 會原子取代舊連線，即使舊 TCP 仍 half-open，也會通知並關閉舊 I/O。延遲送達的舊封包與 Disconnect 因 connection id 已過期而被忽略。
- 房間主動剪除／取代會立即取消舊 writer；一般 read EOF 則保留有界 drain 時間，讓已排隊的 Pong／ACK 等回應可送達。drain 逾時會取消 writer，不留下 detached task。
- 主辦者斷線時轉移給任一仍連線玩家。
- 全部離線後保留 30 秒；超時才從 registry 刪除。記憶體狀態不持久化。
