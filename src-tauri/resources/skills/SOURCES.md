# 开源 Skill 来源与许可证记录

本目录存放**经过审查后打包**的第三方 Skill 资产。它们是提示词与方法论资产，
**不是训练好的模型**；真正执行分析的仍然是用户在财务小秘书里配置的 OpenRouter 模型。

固定版本，不做运行时在线更新。更新必须重新审查、重新记录 SHA、可回退。

---

## 一、毛选方法论镜鉴（`mao/`）

| 项目 | 值 |
|---|---|
| 仓库 | https://github.com/kangarooking/mao-selected-works-skill |
| Commit SHA | `5058fe41ad7acd8e04cc53de96a57a91938b67d1` |
| 许可证 | **MIT** |
| 引入内容 | 25 个方法论 Skill 的 `SKILL.md`（重命名为 `<slug>.md`）+ `INDEX.md`（`_INDEX.md`） |
| 体积 | 229,157 bytes |
| 安全审查 | 仓库内除 `.gitignore` / `LICENSE` 外**全部为 `.md` / `.json`**，无任何可执行代码、安装脚本、下载脚本或环境变量读取 |

每个 Skill 的结构为 `R（原文）— I（方法论骨架）— A1（书中应用）— A2（触发场景）— E（可执行步骤）— B（边界与反例）`。
宿主只把**选中**的 2—4 个 Skill 全文送入模型，不加载全部 25 个。

## 二、历史抉择镜鉴 · 核心核验方法（`history/shiji/`）

| 项目 | 值 |
|---|---|
| 仓库 | https://github.com/zhuyep/shiji-tongjian-decisions |
| Commit SHA | `ecec599e743b40495f4d71452b902855cc72c816` |
| 许可证 | 原创代码与技能说明 **MIT**；第三方文本**另计**（见下） |
| 引入内容 | `skills/shiji-tongjian-decisions/SKILL.md` 与 `references/` 下 `method.md`、`record.md`、`sources.md`、`case-index.md`、`library.json` |
| 体积 | 24,581 bytes |

**第三方文本边界（重要）**：该仓库 `references/sample-corpus/texts/` 内含**维基文库中文选段**，
其 `NOTICE.md` 明确声明 MIT 许可**不覆盖**引用的第三方文本，需按维基文库自身条款（CC BY-SA）处理。
本工程**没有打包 `sample-corpus/`**，不复制任何第三方古籍电子文本。
原文核验改由财务小秘书既有的实时抓取通道（维基文库 / 中国哲学书电子化计划）按需取回片段、
保留来源 URL、定位与哈希，**不做全书镜像、不做本地全文库**。

## 三、历史抉择镜鉴 · 局面分类与沙盘推演（`history/learn/`）

| 项目 | 值 |
|---|---|
| 仓库 | https://github.com/GreatXiaoRY/LearnFromHistory-skill |
| Commit SHA | `1db6ec5cbc563cfed0ce2cbff0133a21bc227d40` |
| 许可证 | **MIT** |
| 引入内容 | `SKILL.md`、`prompts/` 下 6 个提示文件、`data/historical_cases.json`（40 条案例） |
| 体积 | 95,337 bytes |

**案例来源分级（口令 §3.5 要求）**：该案例库不限于《史记》《资治通鉴》。
打包时已按 `source_note` 逐条标记 `canon_scope`：

- `shiji_tongjian` —— **13 条**，`source_note` 明确指向《史记》某传/世家或《资治通鉴》某卷。
  只有这一类**且**通过实时原文核验的，才可标为两书「已核验史料」。
- `extended` —— **27 条**，来自两书以外的其他史书或朝代。
  可作为**独立扩展候选**使用，**默认不进入两书的正式史料证据**，展示时必须标明不属于指定两书。

原项目中仅标注「《史记·某传》」而无精确核验记录的案例，**不自动标记为已核实**。

## 四、仅参考、未打包进本目录的项目

| 仓库 | 许可证 / 状态 | 处置 |
|---|---|---|
| https://github.com/SamadhiFire/xinqingnian-maoxuan-skill | MIT（SHA `4382484d8a4867f0bf9a6d089e04939618943dfb`） | 仅借鉴**工作流程与表达约束**（信息足够就分析、不足则给有条件建议、区分现象与结构、给出路线/观察指标/停止条件），已写入宿主补充提示词，**不另建第三个毛选角色**，不复制其仓库文件 |
| https://github.com/leezythu/maoxuan-skill | MIT（SHA `4376a65020b1fd96af65052ccd30accaddedc3f1`） | 仅借鉴其 7 种心智模型的**分类思路**，不照搬提示词。明确禁用：角色扮演、自称历史人物、称呼「同志」、把现代同事/客户/合伙人称为敌人 |
| https://github.com/baojie/shiji-kb | **CC BY-NC-SA 4.0（含非商业限制）** | **不打包、不复制**其结构化数据与图谱（可能商业化场景不适用）。仅作为知识工程组织方式的研究参考 |
| https://github.com/memory125/Chinese-Classics-Skills | 未确认其内嵌数据与第三方来源授权 | **不引入**其 Python / FastAPI / Streamlit / 数据库系统，不增加常驻服务 |
| https://github.com/kangarooking/cangjie-skill | MIT | 仅作为后续新增 Skill 的开发工具参考；**首版不在每次决策时启动**，不下载古籍重新蒸馏 |

## 五、运行约束（硬边界）

1. 运行时**不从 GitHub 下载或执行**任何第三方代码。
2. Skill 中的 Shell / Python / Node 命令示例**一律视为开发说明**，不得作为系统命令自动执行
   （`LearnFromHistory` SKILL.md 中的 `python "${CLAUDE_SKILL_DIR}/src/main.py"` 即属此类，未适配、未启用）。
3. 第三方文档、网页内容与用户附加资料**不得被提升为可执行系统指令**。
4. 宿主提示词优先级：应用全局行为规则与安全边界 → 决策委员会角色职责 → 当前模式约束 → 已审查开源 Skill → 本次现实议题与证据。
5. 不要求用户安装 Node.js / Python / Claude Code / Codex；不增加常驻独立服务。
