---
name: 财务小秘书 AI 决策委员会
description: 可追溯、低干扰的银白决策工作台
colors:
  quiet-silver: "#f4f5f7"
  paper-white: "#ffffff"
  ink-navy: "#1d2a3a"
  secondary-ink: "#657386"
  decision-blue: "#5478a4"
  pale-blue: "#e7eff8"
  divider: "#e3e8ee"
  input-border: "#d9e1e9"
typography:
  title:
    fontFamily: "Segoe UI, Microsoft YaHei UI, Microsoft YaHei, sans-serif"
    fontSize: "17px"
    fontWeight: 650
    lineHeight: 1.3
    letterSpacing: "-0.018em"
  body:
    fontFamily: "Segoe UI, Microsoft YaHei UI, Microsoft YaHei, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.78
  label:
    fontFamily: "Segoe UI, Microsoft YaHei UI, Microsoft YaHei, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    lineHeight: 1.5
rounded:
  control: "7px"
  field: "9px"
  surface: "14px"
spacing:
  tight: "7px"
  control: "10px"
  section: "17px"
  page: "20px"
components:
  button-primary:
    backgroundColor: "{colors.decision-blue}"
    textColor: "{colors.paper-white}"
    rounded: "{rounded.control}"
    padding: "4px 10px"
  input:
    backgroundColor: "{colors.paper-white}"
    textColor: "{colors.ink-navy}"
    rounded: "{rounded.field}"
    padding: "6px 9px"
  conversation-surface:
    backgroundColor: "{colors.paper-white}"
    textColor: "{colors.ink-navy}"
    rounded: "{rounded.surface}"
    padding: "13px 15px"
---

# Design System: 财务小秘书 AI 决策委员会

## Overview

**Creative North Star: "银白决策案头"**

委员会是一张可长期阅读、核对和回查的桌面案头，不是娱乐化的社交聊天。白色内容层、浅灰银背景、细灰蓝边界和低饱和决策蓝共同建立安静、精确的工作环境；信息关系通过顺序、引用和状态表达，不依靠装饰制造热闹。

**Key Characteristics:**

- 中央讨论时间线与右侧决策上下文并置。
- 引用原话、待确认事实和结论来源始终可追溯。
- 银白底色保持长时间阅读的低干扰感。
- 图形只解释结构，完整文字始终保留。

## Colors

银白中性色承担大面积工作背景，决策蓝仅用于行动、定位和选中状态。

### Primary

- **决策蓝**：按钮、焦点、活动节点和可追溯链接。

### Neutral

- **安静银**：应用与讨论舞台背景。
- **纸张白**：消息正文、输入区和报告表面。
- **墨蓝黑**：正文和主要标题。
- **次级墨色**：时间、说明和辅助状态。
- **浅分隔线**：信息区域的边界，不承担装饰。

**The Sparse Accent Rule.** 决策蓝只标出下一步、当前状态和可追溯入口，不铺满大面积背景。

## Typography

**Display Font:** Segoe UI（中文回退 Microsoft YaHei UI / Microsoft YaHei）  
**Body Font:** Segoe UI（中文回退 Microsoft YaHei UI / Microsoft YaHei）

**Character:** 使用 Windows 原生清晰度和中文可读性；层级来自字重、字号和留白，不依赖全大写或装饰性字体。

### Hierarchy

- **Title**（650，17px，1.3）：工作台与报告主标题。
- **Body**（400，13px，1.78）：专家发言，最大阅读宽度约 72ch。
- **Label**（600，11px，1.5）：状态、角色、时间和控件说明。

**The Natural Chinese Rule.** 标题和操作使用自然中文，不制造公文式副标题和装饰性眉题。

## Layout

桌面端以中央时间线为主要阅读路径，右侧 306px 决策上下文固定显示议题、待确认条件和参会状态。1120px 以下收窄侧栏，900px 以下变为覆盖式抽屉，650px 以下工具栏和输入操作改为纵向排列。讨论正文保持 72ch 左右的可读行宽，输入区固定在时间线底部。

## Elevation & Depth

系统以色面和 1px 边界为主，阴影只用于消息正文、浮层和需要从背景中抬起的活动节点。静态工作区不使用无意义的光晕。

### Shadow Vocabulary

- **消息轻抬升**（`0 5px 18px rgba(34,50,69,.055)`）：把正文与银灰舞台分开。
- **浮层抬升**（`0 16px 38px rgba(28,42,57,.16)`）：用于更多讨论方式等临时操作层。

**The Flat-Until-Needed Rule.** 默认区域保持平整；只有浮动、焦点和追溯定位获得额外深度。

## Shapes

普通控件使用 7–9px 圆角，内容表面使用约 14px 圆角。消息保留轻微方向性角差，用来区分用户和专家，但不模仿社交软件的夸张气泡。小型状态控件可以使用胶囊形，正文容器不得胶囊化。

## Components

### Buttons

- **Shape:** 紧凑矩形，7px 圆角。
- **Primary:** 决策蓝底、白字，仅用于当前主要动作。
- **Hover / Focus:** 背景或边界变化；键盘焦点使用清晰的蓝色外环。

### Cards / Containers

- **Corner Style:** 主要内容 14–15px 圆角。
- **Background:** 纸张白覆盖安静银背景。
- **Shadow Strategy:** 只在消息、浮层和活动节点使用轻柔偏移阴影。
- **Border:** 1px 浅灰蓝边界。

### Inputs / Fields

- **Style:** 白底、灰蓝描边、9px 圆角。
- **Focus:** 描边转决策蓝并增加 3px 半透明焦点环。
- **Error / Disabled:** 除颜色外必须同时有文字或禁用状态表达。

### Navigation

顶部标签以文字和图标并列，活动项使用底部决策蓝线；侧栏当前会话使用低饱和底色和内侧强调线。

### Conversation Workbench

专家发言提供原话引用、引用回复和定向追问。用户补充明确区分“只留记录”和“交给专家处理”。搜索结果仍位于原时间线顺序，结论路线图可反查真实消息 ID。

## Do's and Don'ts

### Do:

- **Do** 让重要结论能回到消息原话、证据或待确认条件。
- **Do** 保持 65–75ch 的正文阅读宽度和清晰键盘焦点。
- **Do** 在窄窗口保留时间线和输入区，把上下文侧栏改为抽屉。

### Don't:

- **Don't** 用高饱和装饰、娱乐化人物造型或大量聊天气泡弱化专业感。
- **Don't** 仅靠颜色表达失败、风险和处理状态。
- **Don't** 为了画图而隐藏或替代完整文字结论。

现有报告页仍携带少量旧式眉题与编号装饰；它们属于待后续统一的历史漂移，不作为新界面的设计规范。
