# Luma 运行时二进制

本目录中的 FFmpeg、FFprobe、mpv 和 Direct3D 编译器二进制不进入 Git 历史，以保持源码仓库轻量并避免超过 GitHub 的普通 Git 单文件限制。

## 必需文件

| 文件 | 大小（字节） | SHA-256 |
|---|---:|---|
| `ffmpeg-x86_64-pc-windows-gnu.exe` | 173194752 | `8E5F30B03FACC9106F3270930C4D53298CF33F190AE2C42C71693C18604FC76C` |
| `ffprobe-x86_64-pc-windows-gnu.exe` | 172976128 | `6E1299F085DEA061A658A01ED1BFDF98C57B67A04FBABF3E212CE18F3D5E649E` |
| `mpv-x86_64-pc-windows-gnu.exe` | 123271680 | `96339A3869BDBAEB4DDE87BD38BADA73DFDD7AC36A9B8B3139A27D947E5DC1F0` |
| `d3dcompiler_43.dll` | 4481992 | `4B074A3976399DC735484F5D43D04B519B7BDEE8AC719D9AB8ED6BD4E6BE0345` |

## 获取方式

从本地已有副本恢复：

```powershell
pwsh -NoProfile -File tools/prepare-runtime-binaries.ps1 -SourceDir ..\Luma\src-tauri\binaries
```

从 GitHub Release 下载：

```powershell
pwsh -NoProfile -File tools/prepare-runtime-binaries.ps1 -ReleaseBaseUrl https://github.com/<owner>/<repo>/releases/download/<tag>
```

脚本会逐个文件校验大小和 SHA-256。校验失败的下载不会保留。

## 许可

mpv、FFmpeg 和 FFprobe 的许可及源码获取信息见 `docs/第三方许可与NOTICE.md`，GPL 全文见 `docs/licenses/`。发布安装包或便携版时必须一并保留这些材料。

