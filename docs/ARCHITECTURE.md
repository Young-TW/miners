# 架構與同步設計

## 設計目標

1. **伺服器單一事實來源**：只有房間 actor 能改變共享／隊伍私有棋盤、比分與排名。
2. **任何隊形都是資料**：FFA、`2v2`、`2v2v3` 共用同一套 `Player.team -> Team.id` 邏輯；競速一樣允許不對稱人數。
3. **操作立即送、差量立即回**：不使用固定遊戲 tick，也不週期重送整張棋盤。
4. **慢客戶端不能阻塞房間**：每個連線都有獨立 I/O task 與有界輸出 queue。
5. **隱藏棋盤不可由同步資料重算**：私有棋盤與 seed 不離開核心／伺服器；競速玩家只拿自己隊伍的格子。

## Crate 邊界

```text
┌────────────────────────────────────────────────┐
│ egui / GPUI / ratatui / headless adapters      │
└──────────────────────┬─────────────────────────┘
                       ▼
             miners-client-core
       runtime + state + net threads + geometry
                       │
                 miners-protocol
                 postcard + TCP
                       │
                 miners-server
                  room actors
                       │
                  miners-core
          Match + Board + team scoring
```

- `miners-core`：無 UI、無 socket。`Board` 保有私有地雷並驗證 no-guess 可解性；`Match` 處理 roster、每隊 `RaceBoard`、revision、完成／爆雷事件與排名。
- `miners-protocol`：雙方共用的型別與 bounded frame codec，避免 wire format 各自漂移。
- `miners-server`：短時間鎖住的房間 registry，加上每房間一個 actor。
- `miners-client-core`：不依賴 UI 框架或 async runtime 的 `ClientRuntime`、原生 socket reader/writer、client state machine、重連資料與中性棋盤幾何。
- `miners` / `miners_client`：現有 egui adapter，只負責畫面、主題、輸入轉換與 repaint 通知，不再擁有連線生命週期邏輯。其他前端的接入邊界見 [前端接入指南](FRONTENDS.md)。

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
- `Welcome` 與 `State` 帶完整 sanitized `RoomSnapshot`。競速模式透過 `snapshot_for(player)` 只選擇該玩家所屬隊伍的棋盤，因此重連與 Resync 也遵守相同隔離。
- `Update` 帶原子棋盤差量與受影響隊伍分數；`Roster` 只帶玩家／隊伍資料。
- 競速採**全域連續 revision**。某隊操作後，同隊成員收到 `board_team=該隊` 的 cells 差量；其他隊收到相同 revision、公開 `race_teams`／`ranking` 與自己棋盤的 `remaining_safe`，但 `cells=[]`。因此對手不會取得格子資訊，也不會因漏掉他隊私有差量而誤判 revision gap。
- 客戶端對 `current + 1` 以外的較新 revision 發出**一次** `Resync`，等待完整快照期間不套用零散差量。本機送出失敗會立即解除 single-flight；已送出但未收到快照時，2 秒後重送。
- 同一批剪除多個慢連線是一個原子 roster 變更，只增加一次 revision，避免健康客戶端承擔人為 gap。
- ≤ current 的封包視為重複／陳舊，忽略其狀態內容。host 位址資訊仍可更新。
- 開始新局與重新整理都以完整 `State` 重設差量基準。

可靠 TCP 正常不會漏封包；gap 檢查保護程式缺陷、狀態重置與未來傳輸實作，並提供明確恢復路徑而非靜默拿錯誤狀態繼續玩。

## 低延遲與背壓

- 客戶端與伺服器都設定 `TCP_NODELAY`，每次 `write_all` 後立即 `flush`。
- Frontend thread 不做 DNS、connect、read 或 write；網路分為專用 reader／writer threads。
- 封包進入 client event queue 時立即呼叫 frontend-neutral notify callback；egui adapter 將其接到 `egui::Context::request_repaint`，GPUI／ratatui 可接自己的喚醒機制，不等 500 ms 保活 tick。
- Server accept/per-connection I/O 分離；房間 actor 不 await socket。
- 每個 server outbound queue 是 256 messages。廣播與單目標 `State`／ACK／Error／Pong 的 `try_send` 失敗都會立即剪除慢連線並通知其他玩家，不會在房間 actor 上等候 socket。
- Client runtime 的 outbound queue 也有界；pending action 限制 64 且同格去重。`ClientRuntime::poll` 統一處理差量、重連 session 更新、Ping 與 Resync timeout，前端最慢每 500 ms 推進一次。
- 棋盤用單一 egui canvas 與 grid lines，不建立一個 widget per hidden cell；依遊戲區可用寬高取較小比例作為共同格邊長，視窗或計分板寬度改變時整盤等比縮放。
- Release 啟用 thin LTO、單 codegen unit，保留正確性同時優化 runtime throughput。

## 競速與 no-guess 規則

- 競速開始時以有玩家的隊伍集合建立私有棋盤，空隊不會卡住整場比賽。
- 一個 `Board` 先在共同中心生成並展開，然後 Clone 給所有參賽隊，因此地雷、數字與起始公開格完全一致。開局格不設玩家 owner，也不計入任何隊伍分數。
- `Match` 另存整場共用的安全座標首開集合。每次 reveal／chord／空白連鎖完成私有棋盤操作後，逐格插入該集合；成功插入代表此隊是全場首開，基本 `+1` 外再加 `+1`。房間 actor 會依序處理競爭操作，因此不需要額外鎖；重開局時清空集合。
- 隊友的操作傳入同一個 `RaceBoard`；不同隊的操作只改自己的副本。第一隊完成並不停止比賽。
- 每次非爆雷完成依序加入 `completed`；每次第一次爆雷依序加入 `exploded`。該隊狀態立即凍結，後續操作回 `TeamFinished`。最後排名為 `completed + reverse(exploded)`；進行中的隊伍只在完成區與爆雷區之間作暫時進度排序。
- 共同模板生成後只計算一次標準 3BV：每個相連空白 opening 及其數字邊界合計一擊，其餘未包含的安全格各一擊。伺服器核心以 monotonic `Instant` 記錄開局，各隊未爆雷完成時以自己的完成時間計算 `3BV/s`，將 `round(3BV × 3BV/s)` 併入該次原子計分差量；爆雷不給速度獎勵。測試傳入固定時間戳，避免依賴 wall clock。
- 爆雷隊伍會看見自己的地雷，其他隊伍收不到這些 cells。全部參賽隊完成或爆雷才將 phase 改為 Finished；第一名完成者為 winners，全部爆雷則 winners 為空。首開與速度獎勵都不改變既有的完成順序排名。
- no-guess 在同一 deterministic seed 上最多產生 128 個候選配置。每個候選都在 fresh board 上展開首格，然後反覆套用：數字剩餘雷數為 0 ⇒ 周圍未知格安全；剩餘雷數等於未知格數 ⇒ 全是雷；以及兩個約束集合的 subset subtraction。任何邏輯推論出的 reveal 若踩雷會拒絕候選。
- 棋盤只在翻完所有安全格時完成；正確標記全部地雷不是完成條件，也不會凍結剩餘操作。完成時正確旗幟各 `+10`，自動翻開的未插旗地雷也由完成隊伍各得 `+10`，兩者不會重複；爆雷展開只公開地雷，不給自動地雷 bonus。no-guess 只接受已證明可實際翻完所有安全格的候選。達到上限回 `NoGuessBoard(128)`，不 fallback 到一般隨機圖，也不在生成失敗時部分改掉舊回合。

## 棋盤與反資料洩漏

- 共享模式第一次有效 reveal 才生成地雷。空間足夠時，第一格與相鄰格都安全；極高密度時至少第一格安全。競速共同中心開局使用同一套生成與安全規則。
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
