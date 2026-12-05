> English | [繁體中文](README.zh.md)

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
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tasks-en-dark.png">
  <img src="docs/screenshots/tasks-en-light.png" alt="QwenASR Studio task list with completed, running, and queued transcriptions">
</picture>

## Why QwenASR Studio

- **An hour of audio in about a minute.** A 32-minute recording is transcribed in about 30 seconds on an M5 Pro, more than twice as fast as other Mac apps running the same Qwen3-ASR 1.7B model. [See the numbers.](#speed)
- **Private by design.** Audio, video, and transcripts are processed on your Mac. Nothing is uploaded.
- **Accurate.** Built on Qwen3-ASR, which recognizes 30 languages and 22 Chinese dialects. It scores 1.36% word error rate on the LibriSpeech test-clean sample below.
- **Subtitles with real timing.** Export `.srt` with word-level timestamps from Qwen3 ForcedAligner, plus `.txt` and `.json`.
- **Batch friendly.** Drop in a pile of files, and the queue shows when everything will be done, based on how fast your Mac has run before.
- **Speed or quality, your call.** Pick Fastest, Fast, Balanced, or Best quality per task.
- **Works with what you have.** Any audio or video FFmpeg can read: mp3, m4a, wav, flac, mp4, mov, mkv, and more.
- **Context prompts.** Give the model names, jargon, or a topic so it spells them right.
- **Japanese anime and galgame models.** Optional fine-tuned models for character dialogue.

## Speed

We transcribed the first 200 utterances of [LibriSpeech](https://www.openslr.org/12) test-clean, joined into one 32-minute file, end to end: model load, voice activity detection, and transcription. Lower is better.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/charts/benchmark-en-dark.svg">
  <img src="docs/charts/benchmark-en-light.svg" alt="Bar chart of end-to-end transcription time for a 32-minute recording. QwenASR Studio takes 20 to 45 seconds; Whisper Transcription takes 63 and 82 seconds; speech-swift takes 85 and 103 seconds.">
</picture>

| App and model                                                      |     Time |   Speed | Word error rate |
| ------------------------------------------------------------------ | -------: | ------: | --------------: |
| **QwenASR Studio**, 0.6B 8-bit (Fastest)                           | **20 s** | **95x** |           1.68% |
| **QwenASR Studio**, 1.7B 8-bit (Balanced)                          | **30 s** | **64x** |           1.36% |
| **QwenASR Studio**, 1.7B full precision (Best quality)             |     45 s |     42x |           1.38% |
| Whisper Transcription, Qwen3-ASR 1.7B ≈6-bit                       |     63 s |     30x |           1.29% |
| Whisper Transcription, Whisper Large v3 Turbo 16-bit               |     82 s |     23x |           1.42% |
| [speech-swift](https://github.com/soniqo/speech-swift), 1.7B 5-bit |     85 s |     23x |           1.99% |
| [speech-swift](https://github.com/soniqo/speech-swift), 1.7B 8-bit |    103 s |     19x |           1.96% |

"Speed" is audio length divided by processing time. Measured on 2026-12-05 on a MacBook Pro with M5 Pro and 64 GB of memory, macOS 27.3. speech-swift ran at commit `ef9f738` with `speech transcribe <file> --stream`. Whisper Transcription was version 16.1 (1611); its times are the "Transcribe Time" the app reports, with language set to English and speaker recognition turned off. Its Qwen3-ASR model is Argmax's Core ML build, compressed with palettization: about 6 bits per weight in the decoder (estimated from file size) and 8 bits in the encoder, plus a small draft model for speculative decoding. Its Large v3 Turbo model is not quantized (16-bit). QwenASR Studio's bit width refers to its text decoder. Word error rate ignores case and punctuation.

Why it is fast. QwenASR Studio decodes many speech segments at once in a single batch, and it uses the neural accelerators in the M5 GPU for matrix math. Macs with M1 to M4 chips are slower but still well above real time. To reproduce the numbers, run `src-tauri/examples/pipeline_bench.rs` (see [CONTRIBUTING.md](CONTRIBUTING.md)).

## Install

You need an Apple Silicon Mac (M1 or newer) running **macOS 26.2 or later**. Intel Macs are not supported.

### Homebrew (recommended)

```bash
brew install --cask gnehs/tap/qwenasr-studio
```

This also installs [FFmpeg](https://ffmpeg.org/) and clears the macOS quarantine flag. To update later:

```bash
brew update
brew upgrade --cask qwenasr-studio
```

To uninstall, run `brew uninstall --cask qwenasr-studio`. FFmpeg stays installed; remove it with `brew uninstall ffmpeg` if nothing else needs it.

### Direct download

1. Download `qwenasr-studio-macos-arm64-app.dmg` from the [latest release](https://github.com/gnehs/QwenASR-tauri/releases/latest).
2. Open the DMG and drag `QwenASR Studio.app` into Applications.
3. Install FFmpeg, for example with `brew install ffmpeg`.
4. If macOS blocks the first launch, run this in Terminal and open the app again:

```bash
xattr -cr "/Applications/QwenASR Studio.app"
```

To build from source, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Your first transcript

1. Open the app. **Settings** shows whether FFmpeg is ready.
2. In **Models**, download a model. `Qwen3-ASR 1.7B` gives the best accuracy; `Qwen3-ASR 0.6B` is smaller and faster.
3. Drag audio or video into **Transcription Tasks**, or click **Add Task**.
4. Pick speed and quality, and a language. **Auto detect** works for most files.
5. Choose output formats (TXT, SRT, JSON) and, optionally, an output folder.
6. Add to the queue. When a task finishes, its details show the transcript and file paths.

<table>
<tr>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/new-task-en-dark.png">
<img src="docs/screenshots/new-task-en-light.png" alt="Add transcription task dialog with model, language, and output format options">
</picture>
</td>
<td>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/details-en-dark.png">
<img src="docs/screenshots/details-en-light.png" alt="Task details showing the transcript and output file paths">
</picture>
</td>
</tr>
</table>

## Which model to use

| Model                           | Download | Best for                                                |
| ------------------------------- | -------: | ------------------------------------------------------- |
| Qwen3-ASR 1.7B                  |   4.7 GB | Best accuracy, including noisy or complex audio.        |
| Qwen3-ASR 0.6B                  |   1.9 GB | Smallest and fastest; fine for clear recordings.        |
| Qwen3-ASR 1.7B JA Anime/Galgame |   4.1 GB | Japanese anime, galgame, and visual novel dialogue.     |
| Qwen3-ASR 0.6B JA Anime/Galgame |   1.6 GB | A smaller option for the same Japanese dialogue.        |
| Qwen3 ForcedAligner 0.6B        |   1.8 GB | Precise SRT timing. The app offers it when you need it. |

Models download from Hugging Face into the app's data folder, so make sure you have the disk space.

The JA Anime/Galgame models are tuned for character dialogue. For meetings, lectures, or news in Japanese, compare them with the original models first.

Precise SRT timing covers Chinese, English, Cantonese, French, German, Italian, Japanese, Korean, Portuguese, Russian, and Spanish. Other languages still export subtitles, with timing estimated from segment length.

## Troubleshooting

**FFmpeg not found.** Install FFmpeg, then quit and reopen the app. **Settings** shows the status and any error.

**Model download is slow or fails.** Models are several gigabytes. Check your connection and free disk space, then retry.

**Where is my SRT file?** In the output folder you chose, or next to the original file if you did not choose one.

## Privacy

- Transcription runs entirely on your Mac. Audio, video, transcripts, and subtitles are never uploaded.
- Models are downloaded directly from Hugging Face.
- Recordings can be sensitive. When reporting an issue, do not attach real files or full transcripts.

## Contributing

Bug reports, ideas, and pull requests are welcome. The [contributing guide](CONTRIBUTING.md) covers setup, testing, and submitting changes.

## License and credits

- [MIT License](LICENSE).
- Built on [second-state/qwen3_asr_rs](https://github.com/second-state/qwen3_asr_rs) and [MLX](https://github.com/ml-explore/mlx).
- Speech models: [Qwen3-ASR](https://github.com/QwenLM/Qwen3-ASR) by QwenLM ([Hugging Face](https://huggingface.co/collections/Qwen/qwen3-asr)).
- JA Anime/Galgame models: fine-tuned by [jaykwok](https://huggingface.co/jaykwok) ([0.6B](https://huggingface.co/jaykwok/Qwen3-ASR-0.6B-JA-Anime-Galgame), [1.7B](https://huggingface.co/jaykwok/Qwen3-ASR-1.7B-JA-Anime-Galgame)).
