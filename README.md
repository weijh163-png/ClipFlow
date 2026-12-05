<p align="center">
  <img src="src-tauri/icons/128x128.png" alt="财务小秘书图标" width="88">
</p>

<h1 align="center">财务小秘书 · ClipFlow</h1>

<p align="center">面向财务和日常办公的 Windows 桌面工具</p>

<p align="center">
  <a href="#你可以用它做什么">看功能</a> ·
  <a href="#开始使用">开始使用</a> ·
  <a href="https://github.com/weijh163-png/ClipFlow/issues">反馈问题</a>
</p>

月末对账时，想尽快找出银行流水和企业日记账里还差哪几笔？核对发票时，想把剩余差异留成一张能逐条复核的表？财务小秘书把这些工作放进一个桌面应用，也能找回刚才复制的内容、贴桌面便签和批量打印凭证。

## 你可以用它做什么

| 你的工作 | ClipFlow 怎么帮你 |
| --- | --- |
| **核对银行流水和日记账** | 「灵犀对账」导入银行流水与企业日记账，自动匹配后可人工复核。未达账项可导出为左右双栏的 Excel 余额调节表，摘要保留收付款方和用途等业务信息。 |
| **追查发票与账套差异** | 「发票对账」按收入金额或销项税核对发票与账套记录。未匹配明细可导出到 Excel，回看凭证号、发票号和来源行。 |
| **重复使用刚复制的内容** | 通过全局快捷键打开剪贴板历史，找回之前复制的文本或图片。需要随时查看的内容可以放进桌面便签。 |
| **整理和打印凭证附件** | 将多份文件加入批量打印队列，也可以在百宝箱打开截图与标注、批量创建文件夹等工具。 |
| **梳理需要权衡的经营问题** | 「AI 决策委员会」让多个角色围绕同一议题讨论。你可以补充材料、追问，并回看发言和报告版本。 |

### 从一份银行流水开始

1. 在「百宝箱」打开「灵犀对账」，导入银行流水和企业日记账。
2. 先看匹配结果，再逐笔复核未达账项。工商银行流水中的「交易日」和「交易时间」分列时，以「交易日」作为日期。
3. 点击「导出 Excel」，得到左右并列的银行余额调节表。左侧列企业日记账未达账项，右侧列银行对账单未达账项，均按先收后付排列。

## 开始使用

- **已有 Windows 便携包**：完整解压后运行 `finance-assistant.exe`。
- **查看公开版本**：前往 [GitHub Releases](https://github.com/weijh163-png/ClipFlow/releases)。发布页暂时没有安装包时，可按下方步骤从源码运行。

剪贴板历史保存在本机。使用已配置的云端 AI 功能时，提交给模型的内容会发送到所选服务，请按自己的数据使用要求选择功能和提供商。

### 从源码运行

Windows 开发环境需要 Node.js、Rust、MSVC C++ Build Tools 和 WebView2。安装方法见 [Tauri 环境准备](https://v2.tauri.app/start/prerequisites/)。

```powershell
git clone https://github.com/weijh163-png/ClipFlow.git
cd ClipFlow
npm ci
npm run tauri dev
```

如需生成 Windows 安装包，运行 `npm run tauri build`。项目使用 Tauri、Rust、React 和 TypeScript。

## 问题反馈

遇到银行或账套格式识别问题时，请附上文件来源、表头和少量脱敏示例。遇到应用问题时，请写明 Windows 版本、操作步骤和具体提示。[提交 Issue](https://github.com/weijh163-png/ClipFlow/issues/new)
