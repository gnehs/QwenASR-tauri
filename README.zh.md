> [English](README.md) | 繁體中文

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/app-icon-dark.png">
    <img src="docs/app-icon-light.png" width="128" height="128" alt="">
  </picture>
</p>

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
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tasks-zh-Hant-dark.webp">
  <img src="docs/screenshots/tasks-zh-Hant-light.webp" alt="QwenASR Studio 任務列表，顯示已完成、轉錄中與排隊中的任務">
</picture>

## 為什麼選 QwenASR Studio

- **轉錄速度快。** 在 M5 Pro 上，32 分鐘的錄音最快約 11 秒完成；跑同一個 Qwen3-ASR 1.7B 模型約 16 秒，速度是其他 Mac App 的三倍以上。[看測試數據。](#速度)
- **資料不離開電腦。** 音訊、影片與逐字稿都在本機處理，不會上傳到雲端。
- **支援多國語言與方言。** 涵蓋 30 種語言與 22 種中文方言，在 LibriSpeech test-clean 測試中字詞錯誤率低至 1.27%。
- **支援字幕與多種格式。** 可輸出逐字時間軸精準的 `.srt` 字幕，也能匯出 `.txt` 與 `.json`。
- **標示誰在說話。** 可選擇辨識說話者，在逐字稿與字幕標示最多 8 位說話者，在 CPU 上與轉錄同時進行，15 分鐘的錄音只多花不到 1 秒。
- **批次處理與時間預估。** 一次加入多個檔案後，系統會依據你這台 Mac 的處理速度估算剩餘時間。
- **依需求調整速度與品質。** 每個任務都能選擇「最快」、「快速」、「均衡」或「最高品質」。
- **常見影音格式都能轉。** 搭配 FFmpeg 後，支援 mp3、m4a、wav、flac、mp4、mov、mkv 等常見格式。
- **加入提示詞提升準確度。** 可預先輸入人名、專有名詞或主題，幫助辨識正確用字。
- **日本動畫與 Galgame 專用模型。** 提供針對角色對白調整的模型可選用。

## 速度

我們以 [LibriSpeech](https://www.openslr.org/12) test-clean 前 200 句串成的 32 分鐘音訊進行完整測試，包含載入模型、偵測人聲與轉錄。處理時間越短越好。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/charts/benchmark-zh-Hant-dark.svg">
  <img src="docs/charts/benchmark-zh-Hant-light.svg" alt="32 分鐘錄音整段轉錄時間的長條圖。QwenASR Studio 需要 11 到 23 秒；其他工具需要 53 到 116 秒。">
</picture>

| 工具與模型                                                                                                               |      時間 |       速度 | 字詞錯誤率 |
| ------------------------------------------------------------------------------------------------------------------------ | --------: | ---------: | ---------: |
| **QwenASR Studio**，0.6B 8-bit（最快）                                                                                   | **11 秒** | **173 倍** |      1.68% |
| **QwenASR Studio**，1.7B 8-bit（均衡）                                                                                   | **16 秒** | **121 倍** |      1.27% |
| **QwenASR Studio**，1.7B 完整精度（最高品質）                                                                            |     23 秒 |      85 倍 |      1.34% |
| [mlx-qwen3-asr](https://github.com/moona3k/mlx-qwen3-asr)，0.6B 16-bit                                                   |     53 秒 |      36 倍 |      1.55% |
| [vllm-metal](https://github.com/vllm-project/vllm-metal)，0.6B 16-bit                                                    |     57 秒 |      34 倍 |      1.90% |
| [Whisper Transcription](https://apps.apple.com/tw/app/whisper-transcription/id1668083311)，Qwen3-ASR 1.7B ≈6-bit         |     63 秒 |      30 倍 |      1.29% |
| [Whisper Transcription](https://apps.apple.com/tw/app/whisper-transcription/id1668083311)，Whisper Large v3 Turbo 16-bit |     82 秒 |      23 倍 |      1.42% |
| [OminiX-MLX](https://github.com/OminiX-ai/OminiX-MLX)，1.7B 8-bit                                                        |     84 秒 |      23 倍 |      1.79% |
| [speech-swift](https://github.com/soniqo/speech-swift)，1.7B 5-bit                                                       |     85 秒 |      23 倍 |      1.99% |
| [mlx-qwen3-asr](https://github.com/moona3k/mlx-qwen3-asr)，1.7B 16-bit                                                   |     98 秒 |      20 倍 |      1.27% |
| [speech-swift](https://github.com/soniqo/speech-swift)，1.7B 8-bit                                                       |    103 秒 |      19 倍 |      1.96% |
| [qwen3-asr-mlx](https://github.com/gabrimatic/qwen3-asr-mlx)，1.7B 16-bit                                                |    111 秒 |      17 倍 |      1.55% |
| [vllm-metal](https://github.com/vllm-project/vllm-metal)，1.7B 16-bit                                                    |    116 秒 |      17 倍 |      1.36% |

速度倍數為「音訊長度 ÷ 處理時間」，字詞錯誤率不計大小寫與標點。測試環境為 MacBook Pro（M5 Pro、64 GB 記憶體、macOS 27.3），測試日期 2026-12-06。各工具設定如下：

- **[Whisper Transcription](https://apps.apple.com/tw/app/whisper-transcription/id1668083311)：** 16.1 版（1611），取 App 顯示的「Transcribe Time」，語言設為英文並關閉說話者辨識。
- **speech-swift：** commit `ef9f738` 的 `speech transcribe <檔案> --stream`。
- **mlx-qwen3-asr：** 0.4.4 版，以命令列工具加上 `--language English` 執行。
- **OminiX-MLX：** commit `3c22ec5` 的 `transcribe` 範例，加上 `--language English`。
- **qwen3-asr-mlx：** 0.3.0 版，以英文、每 30 秒分段呼叫 `transcribe`。使用預設的每 20 分鐘分段時，記憶體用量達 54 GB，被 macOS 強制結束。
- **vllm-metal：** 0.34.0 版，以伺服器方式執行，並調高上傳大小與音訊長度上限。時間只計轉錄請求，不含約 20 秒的伺服器啟動。

QwenASR Studio 會把多段語音放進同一個批次一起解碼，並用 M5 GPU 的神經網路加速器做矩陣運算。M1 到 M4 機型處理速度會略慢於 M5 Pro，但仍明顯快於實際播放時間。若要自行測試，可執行 `src-tauri/examples/pipeline_bench.rs`（見 [CONTRIBUTING.md](CONTRIBUTING.md)）。

## 安裝

需使用 Apple Silicon（M1 或更新晶片）的 Mac，且系統版本為 **macOS 26.2 或更新版本**。不支援 Intel Mac。

### Homebrew（推薦）

```bash
brew install --cask gnehs/tap/qwenasr-studio
```

安裝時會一併裝好 [FFmpeg](https://ffmpeg.org/)，並移除 macOS 的安全性隔離標記。

更新方式：

```bash
brew update
brew upgrade --cask qwenasr-studio
```

移除方式：

```bash
brew uninstall --cask qwenasr-studio
```

FFmpeg 不會隨之移除；若沒有其他程式使用，可執行 `brew uninstall ffmpeg` 解除安裝。

### 直接下載

1. 前往[最新版本](https://github.com/gnehs/QwenASR-tauri/releases/latest)下載 `qwenasr-studio-macos-arm64-app.dmg`。
2. 打開 DMG，將 `QwenASR Studio.app` 拖曳到「應用程式」資料夾。
3. 安裝 FFmpeg（例如在終端機執行 `brew install ffmpeg`）。
4. 若首次開啟被 macOS 阻擋，可在終端機執行以下指令後再重新開啟：

```bash
xattr -cr "/Applications/QwenASR Studio.app"
```

如需自行編譯原始碼，請參閱 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 第一次轉錄

1. 開啟程式，前往「設定」確認 FFmpeg 狀態正常。
2. 到「模型」下載想使用的模型：`Qwen3-ASR 1.7B` 準確度較高；`Qwen3-ASR 0.6B` 檔案較小、速度更快。
3. 將音訊或影片拖入「轉錄任務」，或點選「新增任務」。
4. 選擇速度與品質偏好以及語言；多數情況保持「自動偵測」即可。
5. 選擇輸出格式（TXT、SRT、JSON），也可另外指定儲存資料夾。
6. 加入佇列開始轉錄。完成後可在任務詳情查看逐字稿與輸出檔案位置。

<table>
<tr>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/new-task-zh-Hant-dark.webp">
<img src="docs/screenshots/new-task-zh-Hant-light.webp" alt="新增轉錄任務對話框，顯示已選檔案，並可選擇速度與品質、語言與輸出格式">
</picture>
</td>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/details-zh-Hant-dark.webp">
<img src="docs/screenshots/details-zh-Hant-light.webp" alt="任務詳情，顯示逐字稿與輸出檔案位置">
</picture>
</td>
</tr>
</table>

## 模型怎麼選

| 模型                            | 下載大小 | 適用情境                                       |
| ------------------------------- | -------: | ---------------------------------------------- |
| Qwen3-ASR 1.7B                  |   4.7 GB | 準確度最高，適合背景較吵雜或內容較複雜的錄音。 |
| Qwen3-ASR 0.6B                  |   1.9 GB | 體積最小、速度最快，適合語音清楚的錄音。       |
| Qwen3-ASR 1.7B JA Anime/Galgame |   4.1 GB | 日文動畫、Galgame 與視覺小說的角色對白。       |
| Qwen3-ASR 0.6B JA Anime/Galgame |   1.6 GB | 同類型用途的輕量版本。                         |
| Qwen3 ForcedAligner 0.6B        |   1.8 GB | 產生精準的 SRT 時間軸，需要時程式會提示下載。  |
| Nemotron 3 Diarization          |   103 MB | 辨識說話者，需要時程式會提示下載。             |

模型會從 Hugging Face 下載到程式的資料夾中，下載前請確認磁碟空間充足。

JA Anime/Galgame 模型針對角色對白調整；若要辨識日文會議、講座或新聞，建議先與一般模型比對效果。

精準 SRT 時間軸支援中文、英文、粵語、法文、德文、義大利文、日文、韓文、葡萄牙文、俄文與西班牙文。其他語言仍可匯出 SRT 字幕，時間軸則會依片段長度估算。

## 常見問題

**找不到 FFmpeg 怎麼辦？** 安裝完成後，請完全結束並重新開啟 QwenASR Studio；「設定」頁面會顯示目前狀態與提示。

**模型下載很慢或失敗怎麼辦？** 模型檔案約 1.6 GB 至 4.7 GB。請檢查網路與剩餘磁碟空間後再重新下載。

**SRT 字幕檔存放在哪裡？** 預設與原始檔案放在同一個資料夾；若在任務中另外指定輸出資料夾，則會存到該位置。

## 隱私

- 所有轉錄都在你的 Mac 上完成，音訊、影片、逐字稿與字幕不會上傳。
- 模型檔案直接從 Hugging Face 下載。
- 錄音內容可能包含個人或敏感資訊，回報問題時請勿附上真實錄音檔或完整逐字稿。

## 參與貢獻

歡迎回報問題、提供建議或提交 Pull Request。開發環境設定與送出方式請見 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 授權與致謝

- 採用 [MIT License](LICENSE)。
- 基於 [second-state/qwen3_asr_rs](https://github.com/second-state/qwen3_asr_rs)（Apache 2.0）、[MLX](https://github.com/ml-explore/mlx) 與 [mlx-c](https://github.com/ml-explore/mlx-c)（MIT）開發。
- 語音辨識模型：QwenLM 的 [Qwen3-ASR](https://github.com/QwenLM/Qwen3-ASR)（[Hugging Face](https://huggingface.co/collections/Qwen/qwen3-asr)）。
- 強制對齊模型：QwenLM 的 [Qwen3-ForcedAligner-0.6B](https://huggingface.co/Qwen/Qwen3-ForcedAligner-0.6B)（Apache 2.0）。
- JA Anime/Galgame 模型：由 [jaykwok](https://huggingface.co/jaykwok) 微調（[0.6B](https://huggingface.co/jaykwok/Qwen3-ASR-0.6B-JA-Anime-Galgame)、[1.7B](https://huggingface.co/jaykwok/Qwen3-ASR-1.7B-JA-Anime-Galgame)）。
- 說話者辨識模型：NVIDIA 的 [Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)，使用 aufklarer 轉換的 [Core ML INT8 版本](https://huggingface.co/aufklarer/Nemotron-3-Diarization-100M-CoreML-INT8)（OpenMDW 1.1）。
- 語音活動偵測模型：FireRedTeam 的 [FireRedVAD](https://huggingface.co/FireRedTeam/FireRedVAD)（Apache 2.0），App 內建 tardigrade-doc 轉換的 [ONNX 版本](https://huggingface.co/tardigrade-doc/FireRedVAD_onnx)（Apache 2.0）。
- 影音解碼：[FFmpeg](https://ffmpeg.org/)，需另外安裝。
- 特別感謝 [soniqo/speech-swift](https://github.com/soniqo/speech-swift)（Apache 2.0）。本專案的說話者辨識移植了它的 Nemotron 3 前後處理邏輯，包括 log-mel 特徵、speaker cache 更新與片段後處理。
