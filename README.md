<p align="center">
  <img src="src-tauri/icons/128x128.png" alt="财务小秘书图标" width="88">
</p>

<h1 align="center">财务小秘书</h1>

<p align="center"><strong>本地优先的 Windows 财务效率工具</strong></p>

<p align="center">
  <a href="https://github.com/weijh163-png/ClipFlow/releases/latest"><strong>下载 Windows 版</strong></a> ·
  <a href="#银行对账">看银行对账</a> ·
  <a href="#发票对账">看发票对账</a> ·
  <a href="#日常办公">看日常办公</a>
</p>

月底要核银行流水、查票账差异，还要催回单、整理打印资料。财务小秘书把这些工作放在一个桌面应用里。自动匹配后，直接从未达账项和剩余差异查起，复核时能看到凭证号、发票号和来源行。

**日常对账在本机完成，遇到复杂差异再按需启用 AI。** 银行和发票对账的导入、匹配、手工复核和 Excel 导出都在本机完成，剪贴板历史、待办和便签也保存在本机。直接用本地功能，就能完成日常核对和办公。

遇到摘要写法不一致、金额组合难判断等情况，可以在「AI 设置」填入自己的 API Key，按需开启辅助复核。启用云端 AI 后，该功能使用的必要内容会发送给你选定的服务商。你可以回看建议依据，再人工复核。

> 我平时主要用本地功能，日常对账和办公就够用了。

以下是软件实际界面，交易、任务和消息均为演示数据。

## 银行对账

**导入银行流水和企业日记账，自动匹配后，按四类未达账项逐笔复核。**

![灵犀对账界面，显示匹配结果、四类未达账项和 Excel 导出入口](docs/images/clipflow/bank.png)

在「百宝箱 → 灵犀对账」导入两份文件。软件支持识别工商银行分列的「交易日」和「交易时间」。复核后可导出 Excel 余额调节表，账面与银行两侧并列，摘要保留收付款方及有业务含义的备注。

## 发票对账

**一眼看出哪张票还没对到账、哪张凭证还没对应发票。**

![发票金额核对界面，左右分列账有票未对应和票有账未对应的记录](docs/images/clipflow/invoice.png)

按收入金额或销项税核对发票与账套。同凭证明细可组合核对，剩余差异按账套和发票两侧展示。点「原行」回看凭证号、发票号和来源行，也可以导出剩余明细交给同事复核。

**AI 辅助对账**可在本地匹配完成后按需开启，用来复核剩余明细、提出匹配建议。

## 批量打印

把记账凭证、调节表和报销附件加入同一个打印队列，为各文件设置页码范围和份数，再集中提交。

![批量打印窗口，凭证、调节表与报销附件在同一队列](docs/images/clipflow/print.png)

## 日常办公

<table>
  <tr>
    <th width="33%">剪贴板快捷窗口</th>
    <th width="33%">待办任务</th>
    <th width="33%">AI 快捷回复</th>
  </tr>
  <tr>
    <td valign="top"><img src="docs/images/clipflow/clipboard.png" alt="搜索剪贴板历史，记录旁可创建待办或回复对方"></td>
    <td valign="top"><img src="docs/images/clipflow/tasks.png" alt="待办窗口按今日、本周和本月查看财务任务"></td>
    <td valign="top"><img src="docs/images/clipflow/reply.png" alt="AI 快捷回复按沟通对象和立场生成不同语气的草稿"></td>
  </tr>
  <tr>
    <td valign="top">默认用 <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>V</kbd> 唤出窗口，按关键词找回复制过的内容。收到催票或补资料通知时，可以直接从剪贴板创建待办。</td>
    <td valign="top">把催票、补回单和月结复核排进今日、本周或本月，设好截止时间和提醒，处理完逐条勾选。</td>
    <td valign="top">从剪贴板记录打开「回复对方」，按同事、供应商或客户选择语气，审阅后复制草稿。</td>
  </tr>
</table>

### 桌面上的几个小功能

把常用的对账模板、报销表和归档文件夹放进桌面快捷窗口，下次核账时点开就能用。等回单、等同事确认的几件事，也可以写在便签上贴到桌面。

午休离开工位时，可以用快捷键熄屏。需要晚些时候关机，也可以在百宝箱设好时间。

### AI 决策委员会

遇到回款安排、供应商选择或预算取舍等需要权衡的问题，可以让多个角色围绕同一议题讨论。你可以补充材料、追问争议点，再回看专家发言、证据状态和报告版本。

## 开始使用

- **Windows x64 安装版**：在 [最新公开版本](https://github.com/weijh163-png/ClipFlow/releases/latest) 中下载 <code>setup.exe</code> 安装程序。
- **Windows x64 便携版**：从同一发布页下载 <code>portable.zip</code>，完整解压后运行 <code>finance-assistant.exe</code>。

### 从源码运行

Windows 开发环境需要 Node.js、Rust、MSVC C++ Build Tools 和 WebView2。安装方法见 [Tauri 环境准备](https://v2.tauri.app/start/prerequisites/)。

~~~powershell
git clone https://github.com/weijh163-png/ClipFlow.git
cd ClipFlow
npm ci
npm run tauri dev
~~~

如需生成 Windows 安装包，运行 <code>npm run tauri build</code>。项目使用 Tauri、Rust、React 和 TypeScript。

## 问题反馈

遇到银行或账套格式识别问题时，请附上文件来源、表头和少量脱敏示例。遇到应用问题时，请写明 Windows 版本、操作步骤和具体提示。[提交 Issue](https://github.com/weijh163-png/ClipFlow/issues/new)
