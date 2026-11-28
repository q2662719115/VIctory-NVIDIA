# VIctory 使用指引（中文）

 
仓库里**不含游戏本体**，只有兼容层工具源码。游戏文件需要使用者自行准备。

## 一、这是什么

VIctory 是一个兼容层：让 GTA VI（Xbox Series X|S 版）的 x86-64 代码在 Windows 上原生运行。
它不修改游戏逻辑，而是在底层提供 Xbox 运行时环境，并把主机端的着色器、管线提前翻译成 PC 显卡能执行的格式。

## 二、当前状态

 世界场景大约 **1 帧/秒**，瓶颈完全在帧率，不在功能。

已经能跑通的环节：

| 阶段 | 状态 |
|---|---|
| 启动、首次启动设置页（无障碍/语言/画面/法律条款） | 正常，30 fps |
| 片头视频（带声音） | 正常 |
| 开始界面、存档 | 正常 |
| 载入世界（约 1 分钟） | 正常 |
| 片头过场动画 | 约 1 fps，画面完整（缺光追阴影与环境光遮蔽） |
| 序章任务 | 能进入，约 1 fps |

上游测试机为 RX 6700 XT 12GB（本分支面向 N 卡，实际帧率随显卡与驱动而异）。RX 7800 XT 16GB 跑 A 卡分支会略快，但仍是秒级帧。

## 三、硬件与软件门槛

- Windows 10/11 64 位
- CPU 支持 AVX2
- 支持 Direct3D 12 且达到 Shader Model 6.6 的显卡（世界场景还需要 mesh shader 支持）
- 运行世界场景约需 **33 GB 提交内存**（物理内存 + 页面文件），显存约 **10 GB**；32 GB 内存的机器要先把虚拟内存调大，否则会报 Windows 错误 1455
- 编译需要：Rust（版本固定在 `rust-toolchain.toml`）+ Visual Studio 或其 Build Tools 的「使用 C++ 的桌面开发」工作负载

## 四、编译

```powershell
winget install --id Rustlang.Rustup -e
```

先装好 VS Build Tools 的 C++ 工作负载，然后：

```powershell
$env:CARGO_TARGET_DIR = 'C:\vt'      # 必须设短路径，否则 blake3 的 ml64.exe 报 A1009
cd <本仓库目录>
cargo build --release -p victory
```

产物：`C:\vt\release\victory.exe`

## 五、运行

先把着色器全量预翻译进缓存，避免游戏过程中卡着翻译：

```powershell
C:\vt\release\victory.exe translate --cache --pipelines <游戏目录>\shaders.rpf <游戏目录>\<游戏exe> <游戏目录>\XboxBvhBuilder.dll <游戏目录>\amd_fidelityfx_upscaler_xbox.dll
```

缓存约 1.3 GB，管线库约 27,000 条、4 MB，整体耗时以分钟计；中断也没关系，已生成的部分会保留。

然后启动：

```powershell
C:\vt\release\victory.exe run <游戏目录>\<游戏exe> --execute
```

进入游戏：每个首次启动界面按 A（回车），开始界面再按一次；载入世界约 1 分钟。

## 六、常用配置

| 项 | 说明 |
|---|---|
| `VICTORY_WINDOW_MAX=1920x1080` | 限制窗口最大尺寸（只缩放显示，不改主机渲染分辨率） |
| `VICTORY_HOME` | 数据目录，默认 `%LOCALAPPDATA%\victory\data`（存档、设置、`crashes.log` 都在这里） |
| `VICTORY_D3D12_WARP=1` | 诊断用：改用软件适配器渲染，极慢，用于排查 |
| `VICTORY_LOG=victory_loader=trace,info` | 打开详细日志 |

键盘在没有手柄时充当手柄：WASD/IJKL 左右摇杆、方向键十字键、回车/退格/X/Y 对应 A/B/X/Y、Q/E 与 Z/C 对应肩键与扳机、Esc/Tab 对应菜单/视图。

 

## 八、版权说明

本项目仅提供兼容层，不包含也不分发任何游戏资源。运行所需的游戏文件须由使用者自行合法持有。

本仓库与上游均不提供、不分发游戏数据（含任何网盘、镜像或合集链接）。兼容层工具本身开源，编译方式见第四节。
