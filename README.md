> English | [繁體中文](README.zh.md)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/app-icon-dark.png">
    <img src="docs/app-icon-light.png" width="128" height="128" alt="">
  </picture>
</p>

<h1 align="center">QwenASR Studio</h1>

<p align="center">
  <b>Fast, private speech-to-text for your Mac.</b><br>
  Drop in a recording, get a transcript and subtitles. Nothing leaves your computer.
</p>

<p align="center">
  <a href="https://github.com/gnehs/QwenASR-tauri/releases/latest"><b>Download</b></a> ·
  <a href="#install">Install with Homebrew</a> ·
  <a href="#speed">Speed</a> ·
  <a href="#which-model-to-use">Models</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tasks-en-dark.webp">
  <img src="docs/screenshots/tasks-en-light.webp" alt="QwenASR Studio task list with completed, running, and queued transcriptions">
</picture>

## Why QwenASR Studio

- **Fast.** On an M5 Pro, a 32-minute recording takes as little as 11 seconds. With the same Qwen3-ASR 1.7B model it takes about 16 seconds, more than three times as fast as other Mac apps. [See the numbers.](#speed)
- **Your files stay on your Mac.** Audio, video, and transcripts are processed locally and never uploaded to the cloud.
- **Many languages and dialects.** Covers 30 languages and 22 Chinese dialects, with a word error rate as low as 1.27% on LibriSpeech test-clean.
- **Subtitles and other formats.** Export `.srt` subtitles with precise word-level timing, plus `.txt` and `.json`.
- **Who said what.** Optional speaker recognition labels up to 8 speakers in the transcript and subtitles, running on the CPU alongside transcription; on a 15-minute recording it added under a second.
- **Batches with time estimates.** Add many files at once, and the app estimates the time left based on how fast your Mac runs.
- **Trade speed for quality per task.** Choose Fastest, Fast, Balanced, or Best quality for each task.
- **Common audio and video formats.** With FFmpeg, it handles mp3, m4a, wav, flac, mp4, mov, mkv, and more.
- **Prompts for better accuracy.** Enter names, terms, or a topic up front to help it get the words right.
- **Models for Japanese anime and galgames.** Optional models tuned for character dialogue.

## Speed

We ran a full test on a 32-minute file made from the first 200 utterances of [LibriSpeech](https://www.openslr.org/12) test-clean, covering model loading, voice activity detection, and transcription. Shorter is better.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/charts/benchmark-en-dark.svg">
  <img src="docs/charts/benchmark-en-light.svg" alt="Bar chart of end-to-end transcription time for a 32-minute recording. QwenASR Studio takes 11 to 23 seconds; the other tools take 53 to 116 seconds.">
</picture>

| App and model                                                                                                            |     Time |    Speed | Word error rate |
| ------------------------------------------------------------------------------------------------------------------------ | -------: | -------: | --------------: |
| **QwenASR Studio**, 0.6B 8-bit (Fastest)                                                                                 | **11 s** | **173x** |           1.68% |
| **QwenASR Studio**, 1.7B 8-bit (Balanced)                                                                                | **16 s** | **121x** |           1.27% |
| **QwenASR Studio**, 1.7B full precision (Best quality)                                                                   |     23 s |      85x |           1.34% |
| [mlx-qwen3-asr](https://github.com/moona3k/mlx-qwen3-asr), 0.6B 16-bit                                                   |     53 s |      36x |           1.55% |
| [vllm-metal](https://github.com/vllm-project/vllm-metal), 0.6B 16-bit                                                    |     57 s |      34x |           1.90% |
| [Whisper Transcription](https://apps.apple.com/tw/app/whisper-transcription/id1668083311), Qwen3-ASR 1.7B ≈6-bit         |     63 s |      30x |           1.29% |
| [Whisper Transcription](https://apps.apple.com/tw/app/whisper-transcription/id1668083311), Whisper Large v3 Turbo 16-bit |     82 s |      23x |           1.42% |
| [OminiX-MLX](https://github.com/OminiX-ai/OminiX-MLX), 1.7B 8-bit                                                        |     84 s |      23x |           1.79% |
| [speech-swift](https://github.com/soniqo/speech-swift), 1.7B 5-bit                                                       |     85 s |      23x |           1.99% |
| [mlx-qwen3-asr](https://github.com/moona3k/mlx-qwen3-asr), 1.7B 16-bit                                                   |     98 s |      20x |           1.27% |
| [speech-swift](https://github.com/soniqo/speech-swift), 1.7B 8-bit                                                       |    103 s |      19x |           1.96% |
| [qwen3-asr-mlx](https://github.com/gabrimatic/qwen3-asr-mlx), 1.7B 16-bit                                                |    111 s |      17x |           1.55% |
| [vllm-metal](https://github.com/vllm-project/vllm-metal), 1.7B 16-bit                                                    |    116 s |      17x |           1.36% |

Speed is audio length ÷ processing time, and word error rate ignores case and punctuation. Tested on a MacBook Pro (M5 Pro, 64 GB memory, macOS 27.3) on 2026-12-06. Tool settings:

- **[Whisper Transcription](https://apps.apple.com/tw/app/whisper-transcription/id1668083311):** version 16.1 (1611), timed by the "Transcribe Time" the app reports, with language set to English and speaker recognition off.
- **speech-swift:** `speech transcribe <file> --stream` at commit `ef9f738`.
- **mlx-qwen3-asr:** version 0.4.4, command-line tool with `--language English`.
- **OminiX-MLX:** the `transcribe` example at commit `3c22ec5`, with `--language English`.
- **qwen3-asr-mlx:** version 0.3.0, `transcribe` in English with 30-second chunks. With its default 20-minute chunks it used 54 GB of memory and macOS stopped it.
- **vllm-metal:** version 0.34.0, run as a server with its upload size and audio length limits raised. The time covers the transcription request only, not about 20 seconds of server startup.

QwenASR Studio decodes many speech segments together in one batch and uses the M5 GPU's neural accelerators for matrix math. M1 to M4 Macs are somewhat slower than the M5 Pro but still much faster than real time. To run the test yourself, run `src-tauri/examples/pipeline_bench.rs` (see [CONTRIBUTING.md](CONTRIBUTING.md)).

## Install

Requires an Apple Silicon Mac (M1 or newer) running **macOS 26.2 or later**. Intel Macs are not supported.

### Homebrew (recommended)

```bash
brew install --cask gnehs/tap/qwenasr-studio
```

This also installs [FFmpeg](https://ffmpeg.org/) and removes the macOS quarantine flag.

To update:

```bash
brew update
brew upgrade --cask qwenasr-studio
```

To uninstall:

```bash
brew uninstall --cask qwenasr-studio
```

FFmpeg is not removed with it; if nothing else uses it, run `brew uninstall ffmpeg`.

### Direct download

1. Go to the [latest release](https://github.com/gnehs/QwenASR-tauri/releases/latest) and download `qwenasr-studio-macos-arm64-app.dmg`.
2. Open the DMG and drag `QwenASR Studio.app` into Applications.
3. Install FFmpeg (for example, run `brew install ffmpeg` in Terminal).
4. If macOS blocks the first launch, run this in Terminal, then open the app again:

```bash
xattr -cr "/Applications/QwenASR Studio.app"
```

To build from source, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Your first transcript

1. Open the app and check in **Settings** that FFmpeg is ready.
2. In **Models**, download the model you want: `Qwen3-ASR 1.7B` is more accurate; `Qwen3-ASR 0.6B` is smaller and faster.
3. Drag audio or video into **Transcription Tasks**, or click **Add Task**.
4. Choose speed and quality, and a language. **Auto detect** is fine in most cases.
5. Choose output formats (TXT, SRT, JSON), and optionally a folder to save them in.
6. Add the task to the queue. When it finishes, its details show the transcript and where the output files are.

<table>
<tr>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/new-task-en-dark.webp">
<img src="docs/screenshots/new-task-en-light.webp" alt="Add transcription task dialog with the selected files, speed and quality, language, and output format options">
</picture>
</td>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/details-en-dark.webp">
<img src="docs/screenshots/details-en-light.webp" alt="Task details showing the transcript and output file paths">
</picture>
</td>
</tr>
</table>

## Which model to use

| Model                           | Download | Best for                                                             |
| ------------------------------- | -------: | -------------------------------------------------------------------- |
| Qwen3-ASR 1.7B                  |   4.7 GB | Highest accuracy; good for noisy or complex recordings.              |
| Qwen3-ASR 0.6B                  |   1.9 GB | Smallest and fastest; good for clear speech.                         |
| Qwen3-ASR 1.7B JA Anime/Galgame |   4.1 GB | Character dialogue in Japanese anime, galgames, and visual novels.   |
| Qwen3-ASR 0.6B JA Anime/Galgame |   1.6 GB | A lighter version for the same use.                                  |
| Qwen3 ForcedAligner 0.6B        |   1.8 GB | Precise SRT timing. The app prompts you to download it when needed.  |
| Nemotron 3 Diarization          |   103 MB | Speaker recognition. The app prompts you to download it when needed. |

Models download from Hugging Face into the app's folder. Make sure you have enough disk space first.

The JA Anime/Galgame models are tuned for character dialogue. For Japanese meetings, lectures, or news, compare them with the general models first.

Precise SRT timing covers Chinese, English, Cantonese, French, German, Italian, Japanese, Korean, Portuguese, Russian, and Spanish. Other languages still export SRT subtitles, with timing estimated from segment length.

## Troubleshooting

**FFmpeg not found?** After installing it, quit QwenASR Studio completely and reopen it. **Settings** shows the current status and hints.

**Model download is slow or fails?** Models are 1.6 GB to 4.7 GB. Check your network and free disk space, then download again.

**Where are my SRT files?** By default, in the same folder as the original file. If you chose an output folder for the task, they are saved there.

## Privacy

- All transcription happens on your Mac. Audio, video, transcripts, and subtitles are never uploaded.
- Model files download directly from Hugging Face.
- Recordings may contain personal or sensitive information. When reporting an issue, do not attach real recordings or full transcripts.

## Contributing

Bug reports, suggestions, and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup and how to submit changes.

## License and credits

- Licensed under the [MIT License](LICENSE).
- Built on [second-state/qwen3_asr_rs](https://github.com/second-state/qwen3_asr_rs) (Apache 2.0), [MLX](https://github.com/ml-explore/mlx), and [mlx-c](https://github.com/ml-explore/mlx-c) (MIT).
- Speech recognition models: [Qwen3-ASR](https://github.com/QwenLM/Qwen3-ASR) by QwenLM ([Hugging Face](https://huggingface.co/collections/Qwen/qwen3-asr)).
- Forced alignment model: [Qwen3-ForcedAligner-0.6B](https://huggingface.co/Qwen/Qwen3-ForcedAligner-0.6B) by QwenLM (Apache 2.0).
- JA Anime/Galgame models: fine-tuned by [jaykwok](https://huggingface.co/jaykwok) ([0.6B](https://huggingface.co/jaykwok/Qwen3-ASR-0.6B-JA-Anime-Galgame), [1.7B](https://huggingface.co/jaykwok/Qwen3-ASR-1.7B-JA-Anime-Galgame)).
- Speaker recognition model: [Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization) by NVIDIA, using the [Core ML INT8 export](https://huggingface.co/aufklarer/Nemotron-3-Diarization-100M-CoreML-INT8) by aufklarer (OpenMDW 1.1).
- Voice activity detection model: [FireRedVAD](https://huggingface.co/FireRedTeam/FireRedVAD) by FireRedTeam (Apache 2.0), bundled in the app as the [ONNX export](https://huggingface.co/tardigrade-doc/FireRedVAD_onnx) by tardigrade-doc (Apache 2.0).
- Audio and video decoding: [FFmpeg](https://ffmpeg.org/), installed separately.
- Special thanks to [soniqo/speech-swift](https://github.com/soniqo/speech-swift) (Apache 2.0). Our speaker recognition ports its Nemotron 3 host logic: log-mel features, the speaker cache update, and segment post-processing.
