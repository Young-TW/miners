# Miners / osu!framework frontend

以 `ppy.osu.Framework` 實作的獨立桌面前端，視覺採用 osu!lazer 風格的粉紫配色、斜切主選單、圓形主按鈕與進退場動畫。它連接原本的 `miners-server`，不是單機 demo，也不複製 osu! 的素材或遊戲規則。

## 啟動

需要 **.NET 10 SDK**；不修改全域環境的話可直接使用 Nix：

```bash
nix-shell -p dotnet-sdk_10 --run \
  'dotnet run --project osu/Miners.Desktop/Miners.Desktop.csproj'
```

一般 .NET 環境：

```bash
dotnet run --project osu/Miners.Desktop/Miners.Desktop.csproj
dotnet test osu/Miners.Desktop.Tests/Miners.Desktop.Tests.csproj
```

第一次在 restore 時會由 NuGet 下載已鎖定版本的 `ppy.osu.Framework 2026.1222.0` 及其原生元件。

先在另一個 terminal 啟動既有伺服器：

```bash
cargo run --release -p miners-server
```

UI 預設連到 `127.0.0.1:7000`。OSU 前端可與 egui、GPUI、ratatui 玩家混合進入同一房間。

## 操作

- 主選單 **play** 建房、**join** 用房碼加入；也可在設定頁按 **reconnect** 沿用私人 session。
- 按鈕按下及游標移入時有自製短音效；停用按鈕不播放。音量跟隨 osu!framework 的 effect volume 設定。
- 建房設定包含寬、高、雷數、Shared board／Team race 與 no-guess。
- Lobby 的房主可新增隊伍、套用 FFA、替玩家換隊及開始；玩家可用自己的列或隊伍卡換隊。
- 左鍵翻開隱藏格，或對已翻開的數字 chord；右鍵插旗／取消。
- **flag mode** 讓左鍵也可插旗；已完成或爆雷的競速隊伍不能再送棋盤操作。
- 房主在回合完成後可按 **new round**；**leave** 關閉目前連線。

## 結構

```text
Miners.Desktop/
  MinersGame.cs              根容器、畫面切換與每帧 client poll
  Graphics/                  lazer 風格色彩、控制項與背景
  Screens/                   首頁、連線、Lobby、棋盤與即時計分板
  Networking/
    Models.cs                protocol v2 的 sanitized model
    Postcard.cs              serde/postcard 相容的二進位 codec
    MinersClient.cs          背景 TCP、revision 同步、pending/ACK 與 RTT
```

`Networking/` 是故意獨立的 C# protocol adapter：Rust 的 `postcard` payload 不是 JSON，也無法由 Cargo crate 直接被 .NET 引用。任何 `PROTOCOL_VERSION` breaking change、enum variant 順序或 model 欄位順序改變，都必須同步修改此處；正常應用程式版本升版不等於協定可以不相容地修改。

UI 只在 osu!framework 的 update thread 呼叫 `MinersClient.Poll()`。socket 在背景 task 運作，不會跨 thread 修改 Drawable；畫面僅呈現 server sanitized snapshot／delta，不自行推測地雷或計分。
