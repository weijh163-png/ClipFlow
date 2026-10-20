# 财务小秘书批量打印设计（2026-10-20）

## 目标与取舍

用户可从财务小秘书或 Windows 11 资源管理器第一层右键菜单，将多个 PDF、图片和常用 Office 文档送入同一批量打印窗口；核对清单后才开始打印。图片默认每张单独一页。Office 文档优先交给本机已安装且与文件关联的 WPS/Office，使用 Windows 默认打印机；PDF、图片由随包附带的开源 SumatraPDF 处理，允许选定打印机。未安装办公软件时，Office 项报错并保留在清单中，不改用可能导致版式变化的转换器。

备选方案：全部用系统文件“打印”动作实现更轻，但 PDF/图片的打印机设置和错误反馈不一致；内置 LibreOffice 能脱离本机 Office，但明显增加便携包体积，也可能改变分页。选择混合方案，保留 Office 原版式并降低包体积。

## 用户流程

百宝箱添加“批量打印”。窗口支持添加文件、拖放、删除、调整顺序，展示文件名、类型、来源路径和不支持原因；默认不自动打印。打印前显示打印机、份数和缩放等适用选项，并对 Office 项明确标注“使用 Windows 默认打印机”。点击“开始打印”后，按队列顺序执行；逐项显示“已提交打印队列”“失败”及原因。此处的“已提交”只说明打印程序接受任务，不声称纸张已打印完成。关闭窗口前可再次查看失败项，不重复提交已成功项。

在资源管理器中选择一个或多个支持文件，第一层右键菜单显示“使用财务小秘书批量打印”。点击后同样先进入清单窗口。混合选择时保留可打印项并列出跳过项，绝不因选中就直接打印。右键菜单在百宝箱中明确开启/移除，关闭时清理扩展登记。程序移动到另一目录后需重新开启右键菜单以更新路径。

## 实现边界

1. 打印队列模块验证真实文件路径、扩展名、存在性和重复项；禁止外部命令文本拼接。PDF/图片按所选打印机调用官方 SumatraPDF 便携版命令行；Office 文档按 Windows 文件关联的 `print` 动作逐项调用 WPS/Office，使用系统默认打印机。对工具启动、文件打开和驱动返回错误保留逐项状态。
2. Windows 11 第一层右键菜单使用独立小型 `IExplorerCommand` 扩展与已签名的 sparse MSIX 身份包。扩展从 Explorer 的选中项数组获取完整路径，快速过滤受支持文件，并将文件清单交给主程序；不在 Explorer 的菜单构建线程做文档解析或打印。签名与本机信任是启用前提；开发可用本机自签名证书，正式跨设备分发需要可信发布证书。纯便携 EXE 在未启用扩展时仍可从百宝箱批量打印。
3. 不修改 PDF/图片/Office 默认打开程序，不改变 Windows 默认打印机，不默认注册右键菜单。右键扩展仅绑定 PDF、常用图片、DOC/DOCX、XLS/XLSX、PPT/PPTX 类型；扩展缺失或登记失败时在设置中显示明确原因和可重试入口。
4. 打包保留 SumatraPDF 开源许可证、源代码地址和版本信息。Office 软件由用户本机提供，不随包分发。

## 验收

- 用虚拟打印机验证多份 PDF 与 PNG/JPEG 在确认后按顺序提交；一张图片一页，份数和指定打印机生效。
- 在本机 WPS/Office 关联下验证 DOCX、XLSX、PPTX 使用默认打印机；无关联和不存在文件显示失败项，不阻断其余文件。
- Windows 11 多选 PDF、图片及混合文件，第一层右键进入同一个打印窗口，清单文件数与路径准确；禁用后菜单消失，移动便携目录后重新启用可恢复。
- 打印窗口取消时不产生新任务；失败项可单独重试，已提交项不会重复打印。

## 依据

- SumatraPDF 支持格式与批量命令行打印：<https://www.sumatrapdfreader.org/docs/Supported-document-formats>、<https://github.com/sumatrapdfreader/sumatrapdf/blob/master/docs/md/Printing.md>。
- Windows 11 第一层右键扩展要求：<https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer>。
- 已有开源实现参考：<https://github.com/microsoft/PowerToys/blob/main/doc/devdocs/common/context-menus.md>。
