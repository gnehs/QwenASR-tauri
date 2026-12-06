推薦使用 Homebrew 安裝或更新，會一併安裝 FFmpeg 並自動解除 macOS 隔離標記：

    brew install --cask gnehs/tap/qwenasr-studio
    brew upgrade --cask qwenasr-studio

若直接下載 DMG：此版本為未簽名的 macOS 應用程式。若 macOS 阻擋開啟，請先將 App 拖曳至「應用程式」，再於終端機執行：

    xattr -cr "/Applications/QwenASR Studio.app"

---

We recommend installing or upgrading with Homebrew, which also installs FFmpeg and clears the macOS quarantine flag:

    brew install --cask gnehs/tap/qwenasr-studio
    brew upgrade --cask qwenasr-studio

If you download the DMG directly: this is an unsigned macOS application. If macOS blocks first launch, drag QwenASR Studio.app into Applications and then run the following command:

    xattr -cr "/Applications/QwenASR Studio.app"
