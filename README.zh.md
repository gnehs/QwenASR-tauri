> [English](README.md) | 繁體中文

<h1 align="center">QwenASR Studio</h1>

<p align="center">
  <b>在 Mac 上又快又私密的語音轉文字。</b><br>
  把錄音丟進來，就能拿到逐字稿和字幕。所有資料都不會離開你的電腦。
</p>

<p align="center">
  <a href="https://github.com/gnehs/QwenASR-tauri/releases/latest"><b>下載</b></a> ·
  <a href="#安裝">用 Homebrew 安裝</a> ·
  <a href="#速度">速度</a> ·
  <a href="#模型怎麼選">模型</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tasks-zh-Hant-dark.png">
  <img src="docs/screenshots/tasks-zh-Hant-light.png" alt="QwenASR Studio 任務列表，顯示已完成、轉錄中與排隊中的任務">
</picture>

## 為什麼選 QwenASR Studio

- **一小時的錄音，一分鐘左右就轉完。** 在 M5 Pro 上，32 分鐘的錄音約 35 秒完成，跑同一個 Qwen3-ASR 1.7B 模型，速度將近其他 Mac App 的兩倍。[看測試數據。](#速度)
- **隱私優先。** 音訊、影片與逐字稿都在你的 Mac 上處理，不會上傳。
- **準確。** 採用 Qwen3-ASR，支援 30 種語言與 22 種中文方言。在下方的 LibriSpeech test-clean 測試中，字詞錯誤率只有 1.34%。
- **時間軸精準的字幕。** 用 Qwen3 ForcedAligner 產生字詞級時間戳，輸出 `.srt`，也能輸出 `.txt` 與 `.json`。
- **適合批次處理。** 一次丟進一堆檔案，佇列會依照你這台 Mac 過去的速度，估算全部完成的時間。
- **速度或品質，自己決定。** 每個任務都能選「最快」、「快速」、「均衡」或「最高品質」。
- **手邊的檔案都能用。** FFmpeg 讀得了的音訊或影片都支援：mp3、m4a、wav、flac、mp4、mov、mkv 等。
- **辨識提示詞。** 先告訴模型人名、專有名詞或主題，讓它拼對字。
- **日本動畫與 Galgame 模型。** 可選用針對角色對白微調的模型。

## 速度

我們取 [LibriSpeech](https://www.openslr.org/12) test-clean 的前 200 句，串成一個 32 分鐘的檔案，測整段流程：載入模型、人聲偵測與轉錄。時間越短越好。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/charts/benchmark-zh-Hant-dark.svg">
  <img src="docs/charts/benchmark-zh-Hant-light.svg" alt="32 分鐘錄音整段轉錄時間的長條圖。QwenASR Studio 需要 25 到 57 秒；Whisper Transcription 需要 63 與 82 秒；speech-swift 需要 85 與 103 秒。">
</picture>

| 工具與模型                                                         |      時間 |      速度 | 字詞錯誤率 |
| ------------------------------------------------------------------ | --------: | --------: | ---------: |
| **QwenASR Studio**，0.6B 8-bit（最快）                             | **25 秒** | **75 倍** |      1.67% |
| **QwenASR Studio**，1.7B 8-bit（均衡）                             | **35 秒** | **54 倍** |      1.34% |
| **QwenASR Studio**，1.7B 完整精度（最高品質）                      |     57 秒 |     34 倍 |      1.38% |
| Whisper Transcription，Qwen3-ASR 1.7B ≈6-bit                       |     63 秒 |     30 倍 |      1.29% |
| Whisper Transcription，Whisper Large v3 Turbo 16-bit               |     82 秒 |     23 倍 |      1.42% |
| [speech-swift](https://github.com/soniqo/speech-swift)，1.7B 5-bit |     85 秒 |     23 倍 |      1.99% |
| [speech-swift](https://github.com/soniqo/speech-swift)，1.7B 8-bit |    103 秒 |     19 倍 |      1.96% |

「速度」是音訊長度除以處理時間。測試日期 2026-12-05，機器為 M5 Pro、64 GB 記憶體的 MacBook Pro，系統 macOS 27.3。speech-swift 使用 commit `ef9f738`，指令為 `speech transcribe <檔案> --stream`。Whisper Transcription 使用 16.1 版（1611），時間取自 App 顯示的「Transcribe Time」，語言設為英文，並關閉說話者辨識。它的 Qwen3-ASR 是 Argmax 轉換的 Core ML 版本，以 palettization 壓縮：解碼器約 6 bit／權重（由檔案大小推算），編碼器 8 bit，並附帶一個 speculative decoding 用的小型草稿模型。它的 Large v3 Turbo 沒有量化（16 bit）。QwenASR Studio 標示的 bit 數指的是文字解碼器。字詞錯誤率不計大小寫與標點。

為什麼這麼快：QwenASR Studio 會把多段語音放進同一個批次一起解碼，並用 M5 GPU 的神經網路加速器做矩陣運算。M1 到 M4 的 Mac 會慢一些，但仍遠快於即時。想自己重現這些數字，可以執行 `src-tauri/examples/pipeline_bench.rs`（見 [CONTRIBUTING.md](CONTRIBUTING.md)）。

## 安裝

需要搭載 Apple Silicon（M1 或更新）、執行 **macOS 26.2 或更新版本**的 Mac。不支援 Intel 處理器的 Mac。

### Homebrew（推薦）

```bash
brew install --cask gnehs/tap/qwenasr-studio
```

這會一併安裝 [FFmpeg](https://ffmpeg.org/)，並解除 macOS 的隔離標記。之後要更新：

```bash
brew update
brew upgrade --cask qwenasr-studio
```

移除請執行 `brew uninstall --cask qwenasr-studio`。FFmpeg 不會一起移除；如果沒有其他程式需要，可以用 `brew uninstall ffmpeg` 移除。

### 直接下載

1. 從[最新版本](https://github.com/gnehs/QwenASR-tauri/releases/latest)下載 `qwenasr-studio-macos-arm64-app.dmg`。
2. 開啟 DMG，把 `QwenASR Studio.app` 拖到「應用程式」資料夾。
3. 安裝 FFmpeg，例如執行 `brew install ffmpeg`。
4. 如果第一次開啟被系統擋住，在終端機執行下面的指令，再重新開啟程式：

```bash
xattr -cr "/Applications/QwenASR Studio.app"
```

想自行從原始碼編譯，請參考 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 第一次轉錄

1. 開啟程式，在「設定」確認 FFmpeg 已就緒。
2. 到「模型」下載模型。`Qwen3-ASR 1.7B` 最準確；`Qwen3-ASR 0.6B` 較小也較快。
3. 把音訊或影片拖進「轉錄任務」，或按「新增任務」。
4. 選擇速度與品質，以及語言。大多數檔案保留「自動偵測」即可。
5. 選擇輸出格式（TXT、SRT、JSON），也可以另外指定輸出資料夾。
6. 加入佇列。任務完成後，在詳細資訊中查看逐字稿與檔案位置。

<table>
<tr>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/new-task-zh-Hant-dark.png">
<img src="docs/screenshots/new-task-zh-Hant-light.png" alt="新增轉錄任務對話框，可選擇模型、語言與輸出格式">
</picture>
</td>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/details-zh-Hant-dark.png">
<img src="docs/screenshots/details-zh-Hant-light.png" alt="任務詳情，顯示逐字稿與輸出檔案位置">
</picture>
</td>
</tr>
</table>

## 模型怎麼選

| 模型                            | 下載大小 | 適合情況                                      |
| ------------------------------- | -------: | --------------------------------------------- |
| Qwen3-ASR 1.7B                  |   4.7 GB | 最準確，嘈雜或複雜的錄音也能應付。            |
| Qwen3-ASR 0.6B                  |   1.9 GB | 最小也最快，適合清楚的錄音。                  |
| Qwen3-ASR 1.7B JA Anime/Galgame |   4.1 GB | 日本動畫、Galgame 與視覺小說的角色對白。      |
| Qwen3-ASR 0.6B JA Anime/Galgame |   1.6 GB | 同樣用途的較小版本。                          |
| Qwen3 ForcedAligner 0.6B        |   1.8 GB | 產生精準的 SRT 時間軸，需要時程式會提示下載。 |

模型會從 Hugging Face 下載到程式的資料夾，請預留足夠的磁碟空間。

JA Anime/Galgame 模型針對角色對白微調。若要處理日語會議、講座或新聞，建議先和原始模型比較。

精準的 SRT 時間軸支援中文、英文、粵語、法文、德文、義大利文、日文、韓文、葡萄牙文、俄文與西班牙文。其他語言仍可輸出字幕，時間軸則依片段長度估算。

## 常見問題

**找不到 FFmpeg。** 安裝 FFmpeg 後，完全結束並重新開啟程式。「設定」會顯示狀態與錯誤訊息。

**模型下載很慢或失敗。** 模型有好幾 GB。請確認網路連線與磁碟空間，再重新下載。

**SRT 檔在哪裡？** 在你選的輸出資料夾；沒選的話，就在原始檔案的同一個資料夾。

## 隱私

- 轉錄完全在你的 Mac 上進行。音訊、影片、逐字稿與字幕都不會上傳。
- 模型直接從 Hugging Face 下載。
- 錄音可能含有敏感內容。回報問題時，請不要附上真實檔案或完整逐字稿。

## 參與貢獻

歡迎回報問題、提出想法或送 pull request。[貢獻指南](CONTRIBUTING.md)說明了環境設定、測試與送出變更的方式。

## 授權與致謝

- [MIT License](LICENSE)。
- 基於 [second-state/qwen3_asr_rs](https://github.com/second-state/qwen3_asr_rs) 與 [MLX](https://github.com/ml-explore/mlx) 開發。
- 語音模型：QwenLM 的 [Qwen3-ASR](https://github.com/QwenLM/Qwen3-ASR)（[Hugging Face](https://huggingface.co/collections/Qwen/qwen3-asr)）。
- JA Anime/Galgame 模型：由 [jaykwok](https://huggingface.co/jaykwok) 微調（[0.6B](https://huggingface.co/jaykwok/Qwen3-ASR-0.6B-JA-Anime-Galgame)、[1.7B](https://huggingface.co/jaykwok/Qwen3-ASR-1.7B-JA-Anime-Galgame)）。
