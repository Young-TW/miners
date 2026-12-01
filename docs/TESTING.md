# 測試與驗收

## 一鍵檢查

```bash
# Nix
nix develop --command ./scripts/check.sh

# 已備妥 Rust 與 Linux 視窗開發套件時
./scripts/check.sh
```

腳本依序執行：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features --locked
```

## 自動測試層級

### Core 規則

- 多個 seed 的首次 reveal 安全區、極高密度棋盤。
- 無效 flag reveal 不會提前生成棋盤。
- 相同私有 seed 的確定性、hidden mine sanitize。
- flood fill 去重、chord 旗數條件。
- 2v2v3 與 FFA、隊友共同計分、斷線禁止操作。
- 踩雷扣分、正／錯旗結算、全部安全格時保留正確旗幟與 bonus。
- 同分並列、重新開局保留 roster 並清分數與棋盤。
- 非法尺寸／雷數、寬高各自超過 100（即使總格數合法）、snapshot codec roundtrip、私有 seed 遮除。
- 批次 presence 變更只增加一次 revision，未知玩家不會造成部分更新。

### Protocol

- 同步與 Tokio codec roundtrip。
- 常見 action frame 的 compact-size assertion。
- 空 frame、超過 4 MiB 的宣告長度與 trailing bytes 拒絕。

### Server：真實本機 TCP

- 七個 clients 實際組成 2v2v3，確認人數不被自動平衡，全體收到開局 State。
- 兩個 clients 同時 reveal 同一格：只有一個有效 Update，雙方都有 ACK；Pong barrier 確認無額外 Update。
- 斷線後等 roster 確認，再憑 session token 重連且 player id 不變。
- 有效 session 可直接取代仍在 half-open 狀態的舊連線，新連線可操作且舊 socket 被關閉。
- Client 送出 Ping 後只關閉 TCP write half，仍能收到已排隊的 Pong，不會被誤當成主動剪除。
- 單目標訊息 queue 已滿時會剪除慢連線、轉移 host 並通知健康玩家。
- 同批剪除兩個慢連線只發出一個連續的 roster revision，不制造健康 client 的假 gap。
- 錯誤 protocol version 收到明確 Error。

### GUI-independent client

- Board／score delta 合併、stale/duplicate 忽略。
- revision gap 觸發 Resync 且不半套差量。
- 本機 Resync 送出失敗會解除 single-flight，下一個 gap 可重試；等待 State 逾時也會主動重送。
- pending 同格去重、Action RTT 與 Ping RTT。
- 中文玩家名稱不會發生 UTF-8 截斷 panic。
- 棋盤 pointer 座標與右／下邊界、team color arbitrary ids。
- GUI 實際使用的 `Connection` 對真實 Tokio server 建房、開局、reveal、收 Update／ACK。

## 手動多人驗收

1. 啟動 server，開至少三個 GUI（若要驗證 2v2v3 則七個）。
2. 建房後加入，新增三隊並手動安排不同人數，確認各 client roster 一致。
3. 同時點同一格，確認只計分一次；其他 client 的 owner strip、分數、revision 一致。
4. 驗證空白展開、右鍵旗幟、取消旗幟、數字 chord、負分與並列勝利。
5. 關閉一名非 host client，在 30 秒內按 Reconnect，確認 player/team/棋盤恢復。
6. 關閉 host，確認仍連線玩家取得 host，新 host 可繼續管理。
7. 結束回合後按 NEW ROUND，確認保留分隊、分數歸零、seed 仍不回傳。
8. 將 cell size 調到最小並捲動 100×100 棋盤，確認右／下邊界點擊不會誤選格外座標。
9. 以兩台實機走 LAN/IP，觀察 GUI 的 Ping／Action RTT。公網測試請走 VPN，不宣告未加密的公網部署為安全。

## 傳輸成本檢查

```bash
cargo run --release -p miners-protocol --example size
```

輸出可用來比較改成完整快照同步前的基線。示例會驗證常見 action frame 小於 16 bytes，且單格差量小於完整快照。以目前範例量測的 payload＋4-byte header 大小如下（玩家／隊伍名稱與 varint 數值會影響其他棋局的結果）：

| 訊息 | Bytes |
| --- | ---: |
| Flag action | 10 |
| 單格 flag `Update` | 25 |
| 20×16 Lobby snapshot（不含 `State` 包裝） | 1,835 |
| 20×16 `State` | 1,837 |

### Loopback action latency

```bash
cargo test --release -p miners-server --test network \
  loopback_action_latency -- --ignored --nocapture
```

此基準使用真實 Tokio server 與 TCP client，先暖機 16 次，再執行 256 次 flag／unflag。每次都必須收到恰好一個單格 `Update` 與對應 ACK，最後印出這段完整請求路徑的 mean、p50、p95。它不是 GUI render benchmark，也不代表 LAN／公網延遲；結果會依 CPU、負載、排程與作業系統改變，因此不設容易抖動的 wall-clock 通過門檻。日常 `cargo test` 會跳過此資訊型基準，正確性仍由上述不靠時間門檻的自動測試保證。

本次開發機的 release loopback 驗證結果為 mean **126.4 µs**、p50 **121.6 µs**、p95 **159.9 µs**。這些數字只記錄該次本機執行，不是服務品質保證；不同環境請以上述命令重新測量。
