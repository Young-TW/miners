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
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

## 自動測試層級

### Core 規則

- 多個 seed 的首次 reveal 安全區、極高密度棋盤。
- 無效 flag reveal 不會提前生成棋盤。
- 相同私有 seed 的確定性、hidden mine sanitize。
- flood fill 去重、chord 旗數條件。
- 2v2v3 與 FFA、隊友共同計分、斷線禁止操作。
- 踩雷扣分、爆雷時正／錯旗結算；全部安全格翻完後保留正確旗幟，未插旗而自動翻開的地雷也得 `+10`，但爆雷展開不給此 bonus。
- Shared／Race 標完所有地雷但仍有安全格時保持 Playing，可翻開最後幾格；完成時正確旗幟與自動地雷 bonus 各只結算一次。
- 同分並列、重新開局保留 roster 並清分數與棋盤。
- 非法尺寸／雷數、寬高各自超過 100（即使總格數合法）、snapshot codec roundtrip、私有 seed 遮除。
- 批次 presence 變更只增加一次 revision，未知玩家不會造成部分更新。
- 多個 no-guess seed 的生成結果可重現，且每張被接受的圖都由確定性數字／子集求解器實際翻完所有安全格，不能只用標完全部地雷代替完成；2×2 高雷密度的無解情境必須明確失敗且保持棋盤未生成。
- 子集推理可推出基本數字規則無法直接推出的安全格。
- 競速各隊地雷完全一致、起始公開格一致，隊友同盤而對手棋盤獨立；玩家專屬 snapshot 與私有差量路由不互洩 cells。
- 兩隊依序翻開同一安全座標時，首開隊每格額外 `+1`，後開隊只有基本分；共同開場不領獎，重開局清空首開紀錄。
- 以固定時間戳驗證標準 3BV、`3BV/s` 與 `round(3BV × 3BV/s)` 線性速度獎勵；爆雷不領速度獎勵，完成後不可重複結算。
- 四隊情境驗證先完成先排、爆雷者依時間由晚到早排列、最早爆雷最後；未完成隊伍仍繼續，淘汰隊不可再操作。
- 競速再開局保留模式／分隊、重置分數與排名，重新建立同雷配置；no-guess 生成失敗前先準備新圖，避免切壞舊回合。

### Protocol

- 同步與 Tokio codec roundtrip。
- 常見 action frame 的 compact-size assertion。
- 空 frame、超過 4 MiB 的宣告長度與 trailing bytes 拒絕。

### Server：真實本機 TCP

- 七個 clients 實際組成 2v2v3，確認人數不被自動平衡，全體收到開局 State。
- 兩個 clients 同時 reveal 同一格：只有一個有效 Update，雙方都有 ACK；Pong barrier 確認無額外 Update。
- 斷線後等 roster 確認，再憑 session token 重連且 player id 不變。
- 有效 session 可直接取代仍在 half-open 狀態的舊連線，新連線可操作且舊 socket 被關閉。
- Client 送出 Ping 後只關閉 TCP write half，仍能收到已排隊的 Pong，不會被誤當成主動剪除；writer 正常 drain 完成或房間主動 abort 後，都只 await JoinHandle 一次。
- 單目標訊息 queue 已滿時會剪除慢連線、轉移 host 並通知健康玩家。
- 同批剪除兩個慢連線只發出一個連續的 roster revision，不制造健康 client 的假 gap。
- 錯誤 protocol version 收到明確 Error；實際 v1 Create schema 即使無法用 v2 完整解碼，也能收到 protocol mismatch。
- 三個真實 TCP clients 驗證競速隊友取得相同私有 Flag delta，對手取得同 revision 但空 cells；正式 reconnect Welcome 恢復自己隊伍的已插旗棋盤。
- 三隊真實 TCP 對局實際打出一個完成者與兩個不同先後爆雷者；完成者標完所有地雷後繼續翻完安全格，驗證不會提前凍結，並檢查最終排名、winners、全體公開狀態與 flood-fill 後重複 reveal 的 ACK-only no-op，同時確認他隊操作差量始終不含私有 cells。
- 不可能生成 no-guess 圖時 Start 回明確 Error，房間連線仍存活且可回應後續 Ping。

### Frontend-independent client core

- Board／score delta 合併、stale/duplicate 忽略。
- 對手競速 revision 只更新公開 race_teams／ranking，不碰自己棋盤 cells 或 remaining_safe。
- revision gap 觸發 Resync 且不半套差量。
- 本機 Resync 送出失敗會解除 single-flight，下一個 gap 可重試；等待 State 逾時也會主動重送。
- pending 同格去重、Action RTT 與 Ping RTT；send 失敗回滾 pending。
- Welcome 將重連資料換成同房碼、玩家名稱與私有 session token；leave 清除重連資料。
- offline、非 Playing 與競速已完成／爆雷隊伍的前端棋盤操作資格判定一致。
- `ClientRuntime` 不透過任何 GUI，對真實 Tokio server 建房、開局、reveal、收 Update／ACK 及 Ping/Pong。
- 中性棋盤幾何的 auto-fit、格子原點、pointer 座標與右／下邊界。

### 三種前端 adapters

- egui 座標轉接共用棋盤幾何、team color arbitrary ids；中文玩家名稱不會發生 UTF-8 截斷 panic。
- egui 淺色主題的一般文字、按鈕各狀態與選取文字都有足夠前景／背景對比。
- GPUI 以相同 fitted geometry 驗證縮放後的座標與右／下邊界，點擊只翻譯為 Reveal／Flag（chord 仍由 server 判斷）。
- GPUI 表單導覽與下一次 seed 的前進有獨立測試；再開局不能使用已遮除的 snapshot seed。
- TUI 的游標與選擇移動、Unicode 輸入邊界、視窗 clipping 與棋盤 cell 映射各有不依賴 terminal 的測試。
- TUI 的 terminal setup／teardown 在一般退出與錯誤路徑都需驗證，避免 raw mode 或隱藏游標殘留。

## 手動多人驗收

1. 啟動 server，開至少三個任選 GUI／TUI（若要驗證 2v2v3 則七個）；三個 package 混合連線時行為應一致。
2. 建房後加入，新增三隊並手動安排不同人數，確認各 client roster 一致。
3. 同時點同一格，確認只計分一次；其他 client 的 owner strip、分數、revision 一致。
4. 驗證空白展開、右鍵旗幟、取消旗幟、數字 chord、負分與並列勝利；尚有安全格時標完所有地雷，確認仍可 reveal／chord，翻完安全格才結束。
5. 關閉一名非 host client，在 30 秒內按 Reconnect，確認 player/team/棋盤恢復。
6. 關閉 host，確認仍連線玩家取得 host，新 host 可繼續管理。
7. 結束回合後按 NEW ROUND，確認保留分隊、分數歸零、seed 仍不回傳。
8. 開啟 100×100 棋盤並改變視窗大小與計分板寬度，確認棋盤依可用寬高等比縮放、不裁切，且縮放後點擊座標及右／下邊界仍正確。
9. 以兩台實機走 LAN/IP，觀察 GUI 的 Ping／Action RTT。公網測試請走 VPN，不宣告未加密的公網部署為安全。
10. 建立 Team race，開至少三個 GUI 分成三隊，確認起始格相同；隊友看得到彼此操作，對手只看到公開進度。分別完成與先後爆雷，確認最終名次與「越早爆雷越後」一致。
11. 在競速中關閉再重連隊友，確認其恢復原隊私有棋盤；NEW ROUND 後再次確認相同地雷、共同中心與分數／排名重設。
12. 啟用 No-guess boards 開局，確認顯示設定並完成一張全邏輯圖；再以高雷密度測試明確生成錯誤，確認沒有暗中改用一般隨機圖。
13. 用右上角的 theme 按鈕切換深／淺色，檢查連線頁、Lobby、棋盤、計分板與 Help 的一般文字、主要按鈕、按下／選取狀態、格子對比及圓角卡片；淺色主題不得出現白底白字，縮到最小視窗時確認頁面仍可捲動。
14. 分別用 `cargo run -p miners-gpui` 與 `cargo run -p miners-tui` 各完成一次建房／加入、不對稱分隊、開始、reveal／flag／chord、重連、完成及再開局，確認不是只有畫面展示。
15. 對 TUI 輸入中文與 emoji 玩家名稱，並在 100×100 棋盤、窄小視窗及 resize 後移動游標、翻頁及操作；確認不 panic、版面可安全裁切、選中格始終可見。一般離開、錯誤與 panic 後，terminal 都應恢復一般游標與輸入模式。
16. 分別執行 `cargo build --locked -p miners`、`cargo build --locked -p miners-gpui`、`cargo build --locked -p miners-tui`，確認玩家不需建置另外兩個前端。

## 傳輸成本檢查

```bash
cargo run --release -p miners-protocol --example size
```

輸出可用來比較改成完整快照同步前的基線。示例會驗證常見 action frame 小於 16 bytes，且單格差量小於完整快照。以目前範例量測的 payload＋4-byte header 大小如下（玩家／隊伍名稱與 varint 數值會影響其他棋局的結果）：

| 訊息 | Bytes |
| --- | ---: |
| Flag action | 10 |
| 單格 flag `Update` | 28 |
| 20×16 Lobby snapshot（不含 `State` 包裝） | 1,839 |
| 20×16 `State` | 1,841 |

### Loopback action latency

```bash
cargo test --release -p miners-server --test network \
  loopback_action_latency -- --ignored --nocapture
```

此基準使用真實 Tokio server 與 TCP client，先暖機 16 次，再執行 256 次 flag／unflag。每次都必須收到恰好一個單格 `Update` 與對應 ACK，最後印出這段完整請求路徑的 mean、p50、p95。它不是 GUI render benchmark，也不代表 LAN／公網延遲；結果會依 CPU、負載、排程與作業系統改變，因此不設容易抖動的 wall-clock 通過門檻。日常 `cargo test` 會跳過此資訊型基準，正確性仍由上述不靠時間門檻的自動測試保證。

本次開發機的 release loopback 驗證結果為 mean **116.8 µs**、p50 **113.4 µs**、p95 **134.1 µs**。這些數字只記錄該次本機執行，不是服務品質保證；不同環境請以上述命令重新測量。
