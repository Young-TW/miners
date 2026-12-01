# Miners wire protocol v1

## Transport

- 原生 TCP；雙方啟用 `TCP_NODELAY`。
- 每個 frame 為 `u32 little-endian payload_length`，接著 `payload_length` bytes 的 payload。
- Payload 使用 Rust `postcard` 對 serde 型別做 compact binary 編碼；整數採 varint，enum 不包含欄位名稱。
- 空 frame 無效；最大 payload **4 MiB**。讀取長度後，先驗證上限才配置 buffer。
- 解碼後若有 trailing bytes 視為 malformed frame 並關閉連線。
- 第一個 client message 必須是 `Hello { version, connect }`；`version` 目前為 1。

同步 `read_frame` / `write_frame` 用於 GUI threads；非同步版本用於 Tokio server。兩者呼叫完全相同的 encode/decode 驗證。

## Client messages

| Variant | 用途與授權 |
| --- | --- |
| `Hello` | `Create` 建房或 `Join` 加入；Join 可攜帶原 session 重連 |
| `SetTeam { player, team }` | 玩家改自己；host 可改任何人；僅 Lobby 有效 |
| `AddTeam { name }` | host 新增隊伍；名稱 trim 後 1–24 Unicode chars |
| `MakeFfa` | host 將每人改成獨立隊伍 |
| `Start` | host 從 Lobby 開局，全體收完整 `State` |
| `Restart { config }` | host 在 Finished 後沿用原分隊開新局；Server 加 secret salt |
| `Action { request_id, action }` | `Reveal` 或 `Flag`，index 從 0 起、row-major |
| `Resync` | 要求當前完整 sanitized snapshot；client 等待逾時會重送 |
| `Ping { nonce }` | 量測 RTT，Server 原樣回傳 |

`request_id` 由客戶端在單一連線中分配，可用於取消 pending UI 與配對錯誤／ACK；棋盤真實排序仍由 actor 收到命令的次序決定，不能靠 request id 改變公平性。

## Server messages

| Variant | 內容 |
| --- | --- |
| `Welcome` | 自己的 player id、host、session token、完整 snapshot |
| `State` | 開局、新局、Resync 的完整 snapshot |
| `Roster` | revision、host、players、teams；不含棋盤 |
| `Update(MatchUpdate)` | 原子 cells diff、剩餘安全格、受影響比分、phase、winners |
| `ActionAck` | request id 與裁定後 revision；無效但合法的 no-op 也會 ACK |
| `Pong` | 對應 Ping nonce |
| `Error` | 可選 request id 與人類可讀錯誤 |

## Snapshot 保密不變量

公開的 `CellView`：

```text
index, state(Hidden/Revealed/Flagged), adjacent, mine, player?
```

- 未結束且不是 Revealed 的地雷，快照中一定 `mine=false`。
- 非安全 reveal 的格，`adjacent=0`。
- 真正地雷陣列、私有 RNG、generation seed 不序列化到任何 Server message。
- Client 只能信任 server `revision` 與快照，不可在本機自行計分後覆蓋 server 狀態。

## 相容性政策

`postcard` 依 enum variant 順序編碼。**新增／移動 variant、改欄位順序或型別都是 breaking change**，必須提高 `PROTOCOL_VERSION`，不可只改應用程式版本字串。版本不符會收到 `Error` 後關閉連線。

## 封包大小與測量

單次 Flag/Reveal 只有 enum tag、request id、action tag 與 cell index，以及 4-byte frame header。測試要求一個常見 action frame `<16 bytes`。大範圍連鎖只在該次差量較大，不會週期補送整張棋盤。

可重現測量：

```bash
cargo run -p miners-protocol --example size
```

程式會印出 action frame、單格 Update、Lobby 與 20×16 full State 的實際 bytes。Team 名稱、玩家名稱、較大 varint 與 reveal 數量會改變大小，因此文件不宣稱固定的網路 RTT 或全域封包成本。
