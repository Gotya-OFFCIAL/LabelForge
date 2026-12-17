# Material 3 Expressive — 组件级规范（LabelForge 桌面标签设计器用）

**目标读者**：UI 工程师（egui 0.38 实现）。**主题**：Google Material 3 Expressive（M3 于 2025-05 I/O 发布的表达性升级，m3.material.io 现默认主题）。
**标注约定**：`[官方]` = Google 官方规范值（来源：m3.material.io 官方 spec 页 + Google 官方 token 仓库 material-components/material-web v34.0.21，二者数值一致）；`[适配建议]` = 面向鼠标+键盘桌面端的压缩建议，非官方。
**浅色主题默认**。px 值按 1dp=1px@100% 缩放。

官方来源（关键结论均附）：
- 组件总入口：https://m3.material.io/components
- 官方 token 仓库（数值权威副本）：https://github.com/material-components/material-web/tree/main/tokens/versions/latest/sass
- M3 Expressive 介绍：https://m3.material.io/blog/building-with-m3-expressive
- Compose M3 1.5（含 Expressive 组件）：https://m3.material.io/blog/compose-material-3-is-stable
- State layers：https://m3.material.io/foundations/interaction/states/state-layers
- Elevation：https://m3.material.io/styles/elevation/overview
- Material Symbols：https://developers.google.com/fonts/docs/material_symbols 、https://m3.material.io/styles/icons/applying-icons

---

## 1. 顶部 app bar / toolbar

| 项 | 值 | 标注 |
|---|---|---|
| Medium app bar 高度 | 112px（含 64px 标题区 + 48px 操作区） | [官方] https://m3.material.io/components/app-bars/specs |
| Small app bar 高度 | 64px | [官方] 同上 |
| Docked toolbar 高度 | 64px，container = surface-container，圆角 none | [官方] token `_md-comp-toolbar-docked` |
| Floating toolbar（M3 Expressive 新组件） | 64px 高，elevation 3，圆角 full（胶囊），standard 用 surface-container，vibrant 变体用 primary-container | [官方] https://m3.material.io/components/toolbars |
| 图标按钮（icon button）标准态 | 40×40 命中区（Material web token state-layer 40px；Android 端 48dp 触控目标） | [官方] https://m3.material.io/components/icon-buttons/specs |
| 图标按钮尺寸档 | small 32 / standard 40 / large 48 / xlarge 56 / xxlarge 72 | [官方] 同上 |
| 图标按钮颜色 | 图标色 on-surface-variant；选中态 primary；圆角 full 或 medium（square 变体） | [官方] token `_md-comp-icon-button-standard` |
| 内边距（app bar 内图标按钮） | 首尾各 4px（standard inset），wide inset 8px | [官方] https://m3.material.io/components/app-bars/accessibility |
| 分组方式 | toolbar 内按钮按功能分组，组间 4px（connected button group 变体提供连体按钮），组间竖线分隔可选；toolbar 本身"display frequently used actions relevant to the current page"，页面级导航放 app bar | [官方] https://m3.material.io/components/toolbars/guidelines |
| 标题排版 | small bar：title-large（22px/28px）；medium bar 标题：headline-small（24px/32px） | [官方] token `_md-comp-top-app-bar-small/medium` |

**Expressive 要点**：Expressive 引入 floating toolbar（悬浮胶囊工具条）+ vibrant 变体（primary-container 底色），并把 app bar 在滚动时做透明/收缩处理。桌面设计器建议：主工具栏用 docked toolbar（64px），高频弹层用 floating toolbar 变体。 [官方组件存在] + [适配建议：桌面取 docked]

---

## 2. 侧边面板 / navigation rail / drawer

| 项 | 值 | 标注 |
|---|---|---|
| Navigation rail 宽度 | 80px（无标签）/ 带标签时展开 | [官方] token `_md-comp-navigation-rail`：container-width 80px |
| Rail 选中态 | active indicator 56×32px，圆角 full，选中色 secondary-container，图标 on-secondary-container；标签 label-medium（12px/16px）选中时加粗（weight prominent） | [官方] 同上 |
| Rail 无标签选中指示条 | 56px 高（仅图标时） | [官方] 同上 |
| Navigation drawer 宽度 | 360px，选中指示条 336×56px，圆角 large-end，底部 large-top | [官方] token `_md-comp-navigation-drawer` |
| Drawer 层级 | 覆盖在内容之上，elevation 3（Expressive 侧边面板 side sheet 同级） | [官方] https://m3.material.io/components/side-sheets |
| 层级（z） | drawer/rail 属 app 骨架层，不参与内容 elevation；rail 贴在 surface-container 底色上 | [官方] token：rail 容器色 surface-container |

**适配建议**：LabelForge 左面板（260px）本质是 expanded rail + 内容，右侧属性栏是 drawer 的桌面化。取 rail 的选中语言（secondary-container 指示条 + 加粗标签）用于左面板 tab；属性栏用 drawer 的 surface-container-high 底色区分层级。

---

## 3. 按钮（filled / tonal / outlined / text）

| 项 | 值 | 标注 |
|---|---|---|
| 高度 | 40px（medium 档）；small 32 / large 48 / xlarge 56 | [官方] https://m3.material.io/components/buttons/specs |
| 圆角 | full（胶囊 9999px）；Expressive 按压时圆角动画收缩到 small(8px) 再回弹（spring 动效） | [官方] token `_md-comp-button*`：container-shape corner-full，pressed-container-shape corner-small + spring |
| 水平内边距 | 24px（左右各），label 最小宽度 64px（text 按钮）/ 90px（filled 常用） | [官方] 同上 |
| 字体 | label-large：14px / 20px 行高 / weight 500（medium） | [官方] token `_md-sys-typescale` |
| Filled | primary 底 + on-primary(白) 字，elevation 0，hover/pressed 用 state layer | [官方] token `_md-comp-filled-button` |
| Tonal | secondary-container 底 + on-secondary-container 字 | [官方] token `_md-comp-filled-tonal-button` |
| Outlined | surface 底 + on-surface 字 + 1px outline 边框（outline-variant 色） | [官方] token `_md-comp-outlined-button` |
| Text | 透明底 + primary 字，min-width 64px，padding 8px 水平 | [官方] token `_md-comp-text-button` |
| 高亮辅助色 | tertiary 用于第三级强调（Expressive 强调色） | [官方] 色板 |

**适配建议**：桌面工具栏主操作（Save/Print）用 filled；面板内次要操作用 tonal；破坏性操作 outlined(error)；对话框内次要操作用 text。工具栏内按钮可用 32px small 档提升密度（官方档位存在，不算违规）。

---

## 4. 输入框（outlined / filled）

| 项 | 值 | 标注 |
|---|---|---|
| 高度 | 56px（container） | [官方] https://m3.material.io/components/text-fields/specs |
| 圆角 | outlined：extra-small-top（4px 仅上角）；filled：extra-small-top | [官方] token `_md-comp-outlined/filled-text-field` |
| 标签位置 | floating label：常态浮于框内左上（body-large 16px/24px 字号），聚焦时上移并加粗 | [官方] 同上 |
| 边框 | 常态 1px（outline-variant）；hover 1px；focus 3px（primary 色）；error 时 error 色 | [官方] token：outline-width 1px，focus-outline-width 3px |
| 辅助文本 | supporting-text：body-medium 14px/20px，位于框下方 4px，on-surface-variant 色；error 时 error 色 | [官方] 同上 |
| 禁用 | 整体 opacity 0.38；边框禁用 0.12 | [官方] 同上 |
| 下拉框（select） | 复用 text-field 容器语言（filled/outlined 两族），trailing 下拉图标 24px | [官方] token `_md-comp-filled/outlined-select` |

**适配建议**：属性栏内输入框可压到 40px 高（官方 small 档不存在于 text-field，但 toolbar 按钮 small 32px 先例 + Windows 原生 combo 40px 可参照）；focus 边框保留 2–3px primary 环（键盘焦点可见性优先）。

---

## 5. 下拉框、菜单、对话框

| 项 | 值 | 标注 |
|---|---|---|
| 菜单 container | elevation 2，圆角 extra-small(4px)，底色 surface-container-high；列表行高 48px | [官方] https://m3.material.io/components/menus/specs |
| 菜单项 | 48px 行，label-medium 12px/16px，hover state layer 8% on-surface-variant | [官方] token `_md-comp-menu` |
| 对话框 container | elevation 3，圆角 extra-large(28px)，底色 surface-container-high | [官方] https://m3.material.io/components/dialogs/specs |
| 对话框内边距 | 内容区 padding 24px（官方 guideline 24dp），标题 headline-small 24px/32px，支持文本 body-medium 14px/20px | [官方] token `_md-comp-dialog` |
| 对话框按钮区 | 底部右对齐 actions，text 按钮（label-large，primary 色字），按钮间距 8px；最多 2 个 action，超出用菜单 | [官方] 同上 |
| Snackbar（轻提示） | elevation 3，圆角 4px，单行高 48px / 双行 68px，底部 margin 8px | [官方] token `_md-comp-snackbar` |

**适配建议**：批处理对话框（LabelForge 特有）用 dialog 规格：28px 圆角 + elevation 3 + surface-container-high；进度类长操作不用 dialog（用 snackbar + 状态栏联动）。

---

## 6. 列表行、复选框、开关、滑块、chip

| 项 | 值 | 标注 |
|---|---|---|
| 列表行高 | 56px（standard）；leading 图标 24px、leading 间距 16px、trailing 间距 16px；分割线 1px（outline-variant） | [官方] https://m3.material.io/components/lists/specs |
| 复选框 | 容器 18×18，圆角 2px，state layer 命中区 40×40；选中 primary 底 + on-primary 勾 | [官方] token `_md-comp-checkbox` |
| 开关 | 轨道 52×32px 圆角 full；滑块 20px（未选）/ 24px（选中）/ 28px（按下）；state layer 40px | [官方] token `_md-comp-switch` |
| 滑块 | 轨道 16px 高，滑块 44px 命中区（Expressive 滑块更大：active handle 44px），state layer 40px | [官方] token `_md-comp-slider` |
| Chip（filter chip） | 高 32px，圆角 small(8px)，label-large 14px；选中态 secondary-container 底 | [官方] token `_md-comp-filter-chip` |
| 状态层（所有控件） | hover 8% / focus 10% / pressed 10% / dragged 16% / disabled 0.38 opacity | [官方] https://m3.material.io/foundations/interaction/states/state-layers |

**适配建议**：属性栏/对象列表行高压到 32–36px；复选框命中区保持 40px（state layer 已是官方命中区语义，桌面用 hover 触发即可，不必放大到 48dp 触控尺寸）。

---

## 7. 状态栏 / 底部 bar

| 项 | 值 | 标注 |
|---|---|---|
| Bottom app bar | 高 80px（带 FAB 72px），elevation 2，surface-container 底，圆角 none | [官方] token `_md-comp-bottom-app-bar` |
| Status bar（桌面无官方对应组件） | — | [适配建议] Windows 桌面惯例 24–28px 高，12px caption 字（body-small 12px/16px），surface-container 底 + 顶 1px outline-variant 分隔 |

---

## 8. 状态层（State Layer）

官方规则（https://m3.material.io/foundations/interaction/states/state-layers）：
- 状态层是叠加在控件上的**单色半透明层**，颜色取 on-surface-variant（普通）或 on-primary-container（选中 tint 组件）。
- 透明度（官方 token `md.sys.state.*.state-layer-opacity`）：

| 状态 | 透明度 | 官方 token |
|---|---|---|
| hover | **8%** | `$hover-state-layer-opacity: 0.08` |
| focus | **10%** | `$focus-state-layer-opacity: 0.1` |
| pressed | **10%** | `$pressed-state-layer-opacity: 0.1` |
| dragged | **16%** | `$dragged-state-layer-opacity: 0.16` |
| disabled | 整体 38% opacity（不叠状态层） | `$disabled-state-layer-opacity: 0.38` |

- 焦点环：M3 **不用描边焦点环**，focus = state layer（10%）+ 组件自身指示（如 text-field 边框变 3px primary、rail 选中条）。键盘 Tab 焦点必须可见 → 桌面端在 state layer 之外补 2px primary 焦点环 [适配建议：M3 官方无 focus ring 规范，Windows 无障碍惯例]。
- 状态互斥：hover/focus/pressed 同时命中时只显示优先级最高的一层（pressed > focus > hover）。

---

## 9. Elevation（0–5 级）

官方 token（`md.sys.elevation.level*`，阴影偏移量）：

| 级 | 阴影偏移 | 官方用途 | 表面色映射（浅色） |
|---|---|---|---|
| 0 | 0 | 静止平面：app bar、rail、页面主体、输入框 | surface / surface-container |
| 1 | 1px | 低浮层：hover 出现的小部件 | surface-container |
| 2 | 3px | 菜单、bottom app bar、导航抽屉 | surface-container-high |
| 3 | 6px | 对话框、snackbar、floating toolbar、modal | surface-container-high |
| 4 | 8px | 底部 sheet、菜单的 Expressive 大浮层 | surface-container-high |
| 5 | 12px | 最高浮层（Expressive 全屏遮罩类） | surface-container-highest |

官方原则（https://m3.material.io/styles/elevation/overview）：M3 **不再默认全加阴影**，优先用表面色调差（surface → surface-container → surface-container-high → surface-container-highest）表达层级，阴影只在需要"对抗背景"或"引导交互"时使用；表面色调映射即上表右列。
**桌面简化**（适配建议）：dock 面板全用 0 级 + 色调差；仅菜单/对话框/浮动工具条保留 2–3 级阴影。浅色基色：surface `#FEF7FF`、surface-container `#F3EDF7`、surface-container-high `#ECE6F0`、surface-container-highest `#E6E0E9`、on-surface `#1D1B20`、on-surface-variant `#49454F`、primary `#6750A4`、primary-container `#EADDFF`、secondary-container `#E8DEF8`、on-secondary-container `#4A4458`、tertiary `#7D5260`、outline `#79747E`、outline-variant `#CAC4D0`、error `#B3261E`。（官方 token `_md-sys-color` 浅色上下文）

---

## 10. 图标（Material Symbols）

官方（https://developers.google.com/fonts/docs/material_symbols、https://m3.material.io/styles/icons/applying-icons）：
- 变量字体四轴：`wght`（100–700 笔画粗细）、`FILL`（0 标准 / 1 实心）、`GRAD`（grade）、`opsz`（optical size，**20–48dp**，自动随尺寸调笔画粗细）。
- 官方默认配置：wght 400、opsz 48、GRAD 0、FILL 0；静态默认字体为 opsz 24。
- 组件官方用法：列表/工具栏 leading icon 24px；Expressive 列表图标 20px（`_md-comp-list`：leading-icon-expressive-size 20px）；对话框图标 24px；输入框内 leading/trailing icon 24px。
- 桌面建议 [适配建议]：16px 仅用于行内小图标（配 opsz 20）；20px 用于紧凑工具条与属性栏；24px 为标准（默认 opsz）。同一界面统一一档尺寸+一档 wght（400 或 500），不要混用 FILL 档。

---

## 11. 桌面适配（鼠标+键盘密度压缩）

M3 为触控设计（官方触控目标 48dp：https://m3.material.io/foundations/accessibility/touch-targets），官方组件行高/控件高普遍 40–56px。桌面压缩原则（均为适配建议，数值依据官方档位与 token）：

1. **保留官方语言，压缩尺寸**：所有组件保留官方圆角/颜色/状态层规则，只降高度档（按钮 40→32 small 档；列表行 56→36；输入框 56→40；rail 80px 可保留或移到面板 tab 形态）。
2. **触控目标语义替换为 hover 语义**：48dp 命中区不再强制，但 state layer 的 hover 8% 必须有（鼠标用户唯一的悬停反馈）；键盘 focus 用 10% state layer + 2px primary 环。
3. **密度锚点**：控件高 32px、行高 36px、面板 padding 8px、组间距 8px、工具栏 64px（官方 docked toolbar）→ 可压到 48–56px [适配建议]。
4. **层次靠色调不靠阴影**：dock 面板全部 0 级 elevation，用 surface-container 系列色差分层（官方 elevation 原则），仅浮层带阴影——桌面多面板并排时阴影会互相打架。
5. **Expressive 动效降档**：官方 spring（spatial stiffness 1400/damping 0.9，token `_md-sys-motion`）在桌面截断为 120–180ms 缓动；按压圆角 morph（full→small）保留但缩到 100ms。

---

## 12. LabelForge 组件映射表

把规范落到 LabelForge 的六个区域（egui 实现可直接照抄数值）：

| LabelForge 区域 | 采用官方组件 | 高度 | 间距 | 圆角 | 颜色角色 | 标注 |
|---|---|---|---|---|---|---|
| **顶部工具栏**（FILE/PRINT/TOOLS/INSERT/CANVAS/HISTORY 分组） | docked toolbar + icon buttons | 64px（可压 56） | 组内按钮 4px、组间 8px + 分隔线 | 按钮 none/full 按档 | 工具栏底 surface-container；图标 on-surface-variant；选中工具 primary + 8% state layer；分隔线 outline-variant 1px | [官方结构]+[适配建议尺寸] |
| **左面板**（对象/库/模板/产品 tab） | navigation rail 语言 + 列表 | rail tab 条 40px；列表行 36px | 行 padding 8px；leading icon 区 24px | tab 指示条 full 圆角 32×24px；行 none | tab 底 surface-container；选中指示 secondary-container + on-secondary-container；行 hover 8% state layer；选中行 secondary-container 12% 叠加 | [官方 rail/列表规格]+[适配建议行高] |
| **右属性栏** | drawer 层级 + text fields + chips | 栏 0 级悬浮不适用（dock）→ 底 surface-container；输入框 40px；chip 32px | 属性组间距 16px；label 列 96px 固定；输入框间距 8px | 输入框 4px 上角；chip 8px | 输入框底 surface-container-highest（比左面板高一档制造层级）；focus 边框 2–3px primary；辅助文字 on-surface-variant 14px | [官方色调层级]+[适配建议高度] |
| **画布** | 无对应组件（surface level 0） | — | 8px 网格 | 页面 none | 画布底 surface（`#FEF7FF` 系）或保留现有 `#F4F1EB`；页面 surface-container-lowest（白）；标尺/辅助线 outline-variant | [官方 surface 角色] |
| **状态栏** | status bar（桌面惯例） | 28px | 段间距 16px | none | 底 surface-container；顶 1px outline-variant 分隔；字 body-small 12px/16px on-surface-variant；警告段 error 色 | [适配建议，官方无桌面 status bar] |
| **批处理对话框** | dialog + snackbar | 对话框 elevation 3、圆角 28px；内容 padding 24px；按钮区 text 按钮 label-large 14px/20px、间距 8px 右对齐 | 标题与内容 16px；内容行 36px | 28px（extra-large） | 底 surface-container-high；标题 on-surface 24px/32px；action 字 primary；进度 snackbar 4px 圆角 48px 高、elevation 3 | [官方 dialog/snackbar]+[适配建议进度行] |

### 落地速查（最小 token 集）

```
// 高度
toolbar 64 / control 32 / listRow 36 / input 40 / dialog 28radius / snackbar 48
// 圆角
none 0 / xs 4(输入框上角) / sm 8(chip) / md 12 / lg 16 / xl 28(对话框) / full 9999(按钮、开关、rail 指示条)
// 状态层
hover 0.08 / focus 0.10 / pressed 0.10 / dragged 0.16 / disabled 0.38
// elevation
dock 0(色调差分) / menu 2 / dialog·snackbar·floating 3
// 表面色（浅色官方基线）
surface #FEF7FF · surface-container #F3EDF7 · surface-container-high #ECE6F0 · surface-container-highest #E6E0E9
on-surface #1D1B20 · on-surface-variant #49454F · outline #79747E · outline-variant #CAC4D0
primary #6750A4 · primary-container #EADDFF · on-primary-container #4F378B
secondary-container #E8DEF8 · on-secondary-container #4A4458 · tertiary #7D5260 · error #B3261E
// 字体
label-large 14/20 w500(按钮、菜单项) · label-medium 12/16(rail 标签、辅助) · body-medium 14/20(输入框辅助文本) · headline-small 24/32(对话框标题)
// 图标
24px 标准(opsz 24–48) · 20px 紧凑 · 16px 行内；wght 400 统一；FILL 0
```

> 注：官方基线色为紫调（primary `#6750A4`）。LabelForge 现有 accent `#2563EB`（蓝）不冲突——M3 允许 tonal palette 换色，只需保持角色结构（primary/secondary-container/on-surface-variant 等映射关系），不换色值本身。

---

## 官方 vs 适配 汇总

- **[官方] 硬约束**：状态层透明度 8/10/10/16/38；elevation 0–5 阴影偏移 0/1/3/6/8/12；按钮 40px/full 圆角/label-large 14px；对话框 28px 圆角 elevation 3；菜单 4px 圆角 elevation 2 行高 48px；text-field 56px/focus 边框 3px；列表行 56px；checkbox 18px/switch 52×32/chip 32px；shape scale 4/8/12/16/28/48；Material Symbols 四轴与 opsz 20–48。
- **[适配建议] 桌面化**：控件高度降档（32/36/40）；焦点补 2px primary 环；dock 面板零阴影纯色调分层；动效截断 120–180ms；status bar 28px 为桌面惯例；画布色保留项目现有 `#F4F1EB`（属 surface 角色换色）。


---

# Google Material 3 Expressive 官方设计风格与设计指导页清单

> 调研日期：2026-12-14。仅引用 Google 官方来源：m3.material.io、developer.android.com、Google Design、Android Developers Blog、blog.google；不采用第三方博客作为唯一依据。

## 1. 核心设计原则与普通 M3 的差异

M3 Expressive 不是新系统版本（不是"M4"），而是 Material 3 的一次演进：在 M3 基础上增加研究驱动的新组件、新样式与设计战术，目标是让界面"有情绪、更易用、更吸引人"。官方称其为 2014 年以来研究量最大的更新：46 项研究、超过 18,000 名参与者；研究结论包括：各年龄段用户都更偏好表达性设计，在趣味性、活力、创意、友好度上评分更高，关键 UI 元素在表达性界面中被发现的速度最高快 4 倍。

- **情绪表达（核心）**：界面是用户的"自我延伸"，通过视觉与交互唤起情绪与氛围，建立情感连接；普通 M3 以功能正确、一致性优先，表达性是新增维度。
- **形状**：形状库从基础圆角扩展为 35 种标志性形状，支持形状变形（shape morph）动画；普通 M3 形状以功能角色（容器、组件）为主，装饰性弱。
- **颜色**：更鲜艳、更丰富的动态配色，通过 primary/secondary/tertiary 角色对比强化层级、突出关键操作，支持动态颜色与个性化；普通 M3 配色相对克制。
- **排版**：新增强调型（emphasized）字体样式，支持可变字体，可表达多种情绪状态并自动调整可读性变量，用于编辑式（editorial）版式、强化信息层级与关键动作；普通 M3 排版以中性可读性为主。
- **动效**：新增运动物理系统（motion physics）：空间弹簧（spatial springs）模拟真实物体运动，效果弹簧（effects springs）处理颜色/透明度过渡，使交互更生动、自然、可预测；普通 M3 以缓动曲线（easing）为主，无弹簧物理。
- **组件**：14 个新增或更新的表达性组件（按钮组、FAB 菜单、工具栏、进度指示器等），提供更多配置、形状与强调文本选项。
- **设计战术（tactics）**：官方给出 7 条引导注意力的战术——多样形状、丰富配色、排版引导、内容容器强调、流体动效、组件随情境适配、组合出"hero moments"（全屏焦点时刻，每产品限 1–2 个）。

## 2. 官方设计指导页 URL 清单

**颜色**
- https://m3.material.io/styles/color/system/overview — 颜色系统总览：表达性配色如何用角色对比建立层级并生成可访问调色板。
- https://m3.material.io/styles/color/dynamic-color — 动态颜色（Material You 风格）官方指导。

**排版**
- https://m3.material.io/styles/typography — 排版系统总览：强调型样式、可变字体与 M3 字阶（30 种样式）。
- https://m3.material.io/styles/typography/type-scale-tokens — 字阶 token 明细：baseline 与 emphasized 两套样式的完整规格。

**形状**
- https://m3.material.io/styles/shape/overview-principles — 形状设计原则：35 种形状、圆角策略与形状变形动画的使用准则。
- https://m3.material.io/styles/shape/shape-library — 形状库：35 种标志性形状的清单与适用场景。

**动效**
- https://m3.material.io/styles/motion/overview — 动效系统总览：为表达而设计的动效原则与基础规范。
- https://m3.material.io/styles/motion/overview/how-it-works — 运动物理系统：空间弹簧与效果弹簧的工作机制（M3 Expressive 新增）。
- https://m3.material.io/blog/m3-expressive-motion-theming — 博客：用 Jetpack Compose 为动效物理做主题化。

**组件**
- https://m3.material.io/components — 组件总览：全部组件目录，含 14 个表达性组件的入口。
- https://m3.material.io/components/buttons — 按钮（含按钮组、FAB、分裂按钮等）的表达性规格与状态。
- https://m3.material.io/components/app-bars — 应用栏与工具栏：表达性顶栏/工具栏的形态、形状与状态规格。

**无障碍**
- https://m3.material.io/foundations/accessible-design/overview — 无障碍设计总览：让不同能力的用户都能导航、理解并使用界面。
- https://m3.material.io/foundations/designing/color-contrast — 颜色对比度规范：确保文本与组件满足可访问对比要求。
- https://m3.material.io/foundations/overview/assistive-technology — 辅助技术：UI 如何与屏幕阅读器等辅助技术协作。

**布局**
- https://m3.material.io/foundations/layout/layout-overview — 布局总览：间距、网格、窗口尺寸与布局结构原则。
- https://m3.material.io/foundations/layout/grids-spacing — 网格与间距：8dp 间距体系与网格列规范。
- https://m3.material.io/foundations/layout/breakpoints — 断点规范：响应式断点定义与大屏幕/折叠屏适配。

**基础与背景（Foundations / 博客 / Android 官方）**
- https://m3.material.io/foundations — 基础总览：无障碍、布局、交互等设计基础。
- https://m3.material.io/blog/building-with-m3-expressive — 官方发布博客：M3 Expressive 完整介绍与 7 条设计战术。
- https://design.google/library/expressive-material-design-google-research — Google Design 研究库：46 项用户研究背后的方法论与结论。
- https://developer.android.com/develop/ui/compose/designsystems/material3 — Android 官方：在 Compose 中使用 Material 3 / M3 Expressive 的开发指南。
- https://developer.android.com/design/ui/wear/guides/get-started/levels-expression — 表达层级：foundational / excellent / transformational 三档表达程度的官方定义。
- https://android-developers.googleblog.com/2025/08/introducing-material-3-expressive-for-wear-os.html — Android Developers Blog：Wear OS 上 M3 Expressive 的设计实践。
- https://blog.google/products/android/material-3-expressive-android-wearos-launch — Google 官方博客：M3 Expressive 面向 Android 与 Wear OS 的发布。

## 3. 适合桌面 UI 的 10 条可执行设计规则

1. [官方] 用形状制造焦点：关键操作容器可选用与周围不同的圆角/形状（如方形与圆形混用），通过形状差异引导注意力。
2. [官方] 用颜色角色对比分层：primary/secondary/tertiary 角色不要平铺使用，让主操作与背景表面形成明确对比，避免元素相互融合。
3. [官方] 关键文本与动作使用强调型排版（emphasized 样式/更重字重），建立编辑式层级，别让所有文字权重相同。
4. [官方] 动效统一使用运动物理弹簧（空间弹簧用于位移，效果弹簧用于颜色/透明度），替代手写缓动曲线，保证过渡自然可预测。
5. [官方] 形状变形动画用于状态切换（如方形→圆形、展开/收起），让容器变化有连贯的物理感。
6. [官方] 内容分组呈现：用容器、留白与表面明度把相关信息聚成逻辑分组，最重要的内容映射到最亮的表面。
7. [官方] 全产品只做 1–2 个 hero moments，把表达性资源集中投放在最关键的交互上，避免处处强调导致混乱。
8. [桌面适配] 利用大屏幕断点与规范布局：桌面窗口按官方断点规范展开为多栏布局，组件随窗口尺寸自适应而非简单缩放。
9. [桌面适配] 桌面端以悬停态补足触屏缺失的反馈：将表达性动效与形状变化落到 hover/focus 状态，保持"有情绪"但不增加操作负担。
10. [桌面适配] 表达性服从可访问性底线：任何形状/颜色/动效变化先过对比度与减少动态效果（reduce motion）检查，动效可关闭且不阻塞功能。

## 4. 5 条"不要做"

1. 不要把 M3 Expressive 当作独立新系统迁移：它不是 M4，不要废弃既有 M3 资产、另起一套主题，而是在现有 M3 上增量启用表达性特性。
2. 不要堆砌表达性战术：形状、强调排版、弹簧动效、鲜艳配色同时用在每个元素上，会稀释注意力——官方明确 hero moments 限 1–2 个。
3. 不要为了形状而牺牲层级：官方警告"过小的形状会让关键操作显得不重要"，别用装饰性形状弱化核心动作。
4. 不要牺牲对比度：官方警告"没有对比，元素会相互融合"，鲜艳配色与形状变化不得以牺牲文本对比度为代价。
5. 不要忘记无障碍与减少动态效果：动效弹簧与形状变形应提供减少动效的替代路径，表达性不能以可访问性为代价。

> 说明：以上原则与 URL 均出自 Google 官方页面（发布博客正文经浏览器实读确认），"不要做"条目对应官方博客中的 Caution 提示与表达层级规范；[桌面适配] 条目为基于官方大屏幕/断点规范的落地推论，非官方原文。


---

# Material 3 Expressive 官方设计调研（b2）

> 仅引用 Google 官方来源：m3.material.io、developer.android.com、Android Developers Blog、Google Design。调研日期：2026-12-14。

## 1. 官方页面索引

### 颜色
- https://m3.material.io/styles/color/system/overview — M3 颜色系统总览：HCT 色彩空间、tonal palette 算法与 26+ 颜色角色。
- https://m3.material.io/styles/color/roles — 颜色角色规范：primary/secondary/tertiary 与 surface 角色的 token 映射。
- https://m3.material.io/styles/color/choosing-a-scheme — 如何为产品选择静态或动态配色方案。

### 排版
- https://m3.material.io/styles/typography — M3 排版系统：30 种字阶（15 baseline + 15 emphasized）与 Roboto Flex 可变字体。
- https://m3.material.io/blog/building-with-m3-expressive — M3 Expressive 官方发布博客（2025-05-13），总览新组件、运动物理系统、强调排版与战术。

### 形状
- https://m3.material.io/styles/shape/overview-principles — M3 形状原则：35 个新形状、shape morph、圆角 scale 与"张力"美学。

### 动效
- https://m3.material.io/styles/motion — 运动物理系统：expressive/standard 两套 spring 方案，替代旧的 easing+duration。
- https://m3.material.io/blog/m3-expressive-motion-theming — Compose Material 3 1.4.0-alpha14 运动主题化实现指南。
- https://developer.android.com/jetpack/androidx/releases/compose-material3 — Compose Material 3 版本发行页：含 Expressive 组件与主题。

### 组件
- https://m3.material.io/components/buttons — 按钮：新增 toggle 变体、更多尺寸/形状，按下与选中时 shape morph。
- https://m3.material.io/components/toolbars — 工具栏：新增 docked/floating 两种 Expressive 变体取代 bottom app bar。
- https://m3.material.io/components/text-fields — 文本字段：filled/outlined 两变体（Expressive 未为其新增专属变体）。
- https://m3.material.io/components/menus — 菜单：新增 vertical menu，含 vibrant 配色与 shape morph 选中态。
- https://m3.material.io/components/dialogs — 对话框：基础/全屏两变体，Expressive 世代加大圆角与标题字号。
- https://m3.material.io/components/lists — 列表：新增 expressive 变体（segmented 视觉样式、slots、高亮选中态）。
- https://m3.material.io/components/chips — Chip：filter/input 改为 Expressive 样式，assist/suggestion 迁移为 XS 按钮。
- https://m3.material.io/components/navigation-rail — 导航轨：新增 collapsed/expanded 两档宽度取代 baseline。

### 布局
- https://m3.material.io/foundations/layout/breakpoints — 响应式断点与 canonical layout，是组件自适应折叠/大屏的基础。
- https://m3.material.io/get-started — M3 入门页：说明 Expressive 是 M3 的演进而非新版本（不是 M4）。
- https://m3.material.io/components/navigation-bar — 导航条：小屏 Expressive 世代导航组件，与 rail 同源的 vibrant 样式。

### 无障碍
- https://m3.material.io/styles/color/system/overview — 颜色系统内建三档对比度（contrast levels），满足不同视力需求。
- https://m3.material.io/foundations/usability/applying-m-3-expressive — 以概念呼吸 App "Aura" 演示 Expressive 真实流程应用。
- https://developer.android.com/develop/ui/compose/components/progress — 进度条 Expressive 更新：新增波浪 Linear/Circular 变体。

### 官方博客
- https://android-developers.googleblog.com/2025/05/whats-new-in-jetpack-compose.html — I/O 2025 Compose 更新：Material Expressive 组件与样式落地。
- https://android-developers.googleblog.com/2025/08/introducing-material-3-expressive-for-wear-os.html — Wear OS 的 M3 Expressive：边缘贴合按钮、TransformingLazyColumn、spring 动效。
- https://m3.material.io/blog/compose-material-3-is-stable — Compose Material 3 1.5.0 stable：Expressive 组件与主题转正（2026-11）。
- https://developer.android.com/design/ui/wear/guides/get-started — Wear OS M3 Expressive 设计语言页：边缘贴合容器与分组容器。
- https://developer.android.com/design/ui/wear/guides/get-started/benefits — Expressive 设计收益页：研究证明的可访问性与跨产品一致性收益。

## 2. Expressive 与标准 M3 的视觉差异

- **颜色 tonal**：Expressive 扩展配色范围以"锐化层级、澄清关键操作"，支持 vibrant 视觉样式（primary/secondary/tertiary 混排 + surface tone 层级）；动态色依旧可用，且颜色角色提供三档对比度 token。[官方]
- **形状 morph**：形状库新增 35 个形状与内置 morph 动画，方形↔圆形可平滑过渡；按钮按下/选中、菜单焦点切换、loading indicator 都靠 morph 表达状态。官方明确鼓励用锐角制造"张力"。[官方]
- **大字排版**：字阶从 15 种扩到 30 种——新增 15 种 emphasized 样式（更重字重），用于选中态、主操作、未读消息等强调时刻；配合 Roboto Flex 可变字体的 weight/width 轴做编辑式排版。[官方]
- **Spring 动效**：旧系统基于 easing+duration，Expressive 改为物理 spring（stiffness/damping/velocity），分 spatial（位移/尺寸/圆角，会过冲回弹）与 effects（颜色/透明度，不过冲）两类，各分 default/fast/slow 三速；expressive 方案 bounce 更强，standard 方案更克制。[官方]

## 3. 组件清单（Expressive 新特性）

- **Toolbar**：新增 docked toolbar 取代 bottom app bar（更矮、更灵活）与 floating toolbar（横/竖布局、可容纳更多控件、可配 FAB）；配色支持 standard/vibrant。[官方]
- **Button**：新增 toggle 变体（filled/elevated/tonal/outlined 四种风格）与 5 档尺寸（XS→XL）；按下和选中时形状 morph（round/square 互变），实现 spring 弹性反馈。[官方]
- **Text field**：官方 Expressive 更新未为其设专属变体，维持 filled/outlined 两变体；Expressive 世代的变化体现在宿主环境（vibrant 菜单、更大圆角对话框）与强调排版上。[官方]
- **Menu**：新增 vertical menu（推荐用于新设计），圆角 + standard/vibrant 双配色 + 更多选中态；子菜单间焦点移动时角形状 morph 高亮当前项；Android 上可用 gap 分组。[官方]
- **Dialog**：基础对话框容器圆角 28dp、标题更大更暗、内边距加大以适配 Expressive 世代形状与字阶；全屏对话框圆角为 0 保持沉浸。[官方]
- **List**：新增 expressive 变体：segmented 分段视觉样式、高亮选中态、leading/content/trailing 三 slot 自定义布局；baseline 变体仍可用但不推荐用于新设计。[官方]
- **Chip**：filter/input chip 换 Expressive 样式（未选中 12dp 圆角、选中全圆角），assist/suggestion chip 不再推荐、迁移为 extra-small 按钮（方角、outlined/elevated）；Compose 中 Expressive 名为 vibrant。[官方]
- **Navigation rail**：新增 collapsed（取代 baseline rail）与 expanded（取代 navigation drawer）两档宽度；expanded 支持非模态/模态、可折叠回 collapsed 或隐藏；竖向项激活标签色改为 secondary。[官方]

## 4. 桌面端落地建议

1. [官方] 优先采用 expressive 运动方案作为产品默认，仅工具类场景降级 standard；spatial 用 default 速、effects 无过冲。
2. [官方] 桌面大窗口用 expanded navigation rail 取代 navigation drawer，rail 固定位置、3–7 个目的地 + 可选 FAB。
3. [官方] 关键操作按钮用 toggle 变体 + emphasized 字阶，选中态做 shape morph（round↔square），形成"活"的反馈。
4. [官方] 菜单统一用 vertical menu + vibrant 配色表达高强调，普通操作用 standard；子菜单焦点切换配角形状 morph。
5. [官方] 列表新设计一律用 expressive 变体（segmented + slots），选中项配 emphasized 文本强化层级。
6. [官方] 全场只安排 1–2 个 hero moment：多战术叠加（大字 + vibrant + morph）做出编辑式焦点时刻，其余保持克制。
7. [桌面适配] 桌面端 1200px+ 宽屏通过 Expanded rail + canonical layout 组织三栏；Expressive 官方明确支持 foldable/大屏自适应。
8. [桌面适配] 鼠标场景保留 spring 但收敛 bounce：spatial default 速即可，避免大面板全屏 morph 造成拖沓；hover 态用 effects spring。
9. [桌面适配] 中文/CJK 文本注意 emphasized 字重放大后笔画糊连，标题级用 emphasized、正文保持 baseline；行高按语言脚本高度档自适应。
10. [桌面适配] 高密度工具栏（docked/floating）承载多控件时用 standard 配色，只在主操作入口给 vibrant，防止强调通胀。
