# Material 3 Expressive 官方设计调研（b2）

> 仅引用 Google 官方来源：m3.material.io、developer.android.com、Android Developers Blog、Google Design。调研日期：2026-12-14。

## 1. 官方页面索引

### 颜色
- https://m3.material.io/styles/color/system/overview — M3 颜色系统总览：HCT 色彩空间、tonal palette 算法与 26+ 颜色角色。
- https://m3.material.io/styles/color/roles — 颜色角色规范：primary/secondary/tertiary 与 surface 角色的 token 映射。

### 排版
- https://m3.material.io/styles/typography — M3 排版系统：30 种字阶（15 baseline + 15 emphasized）与 Roboto Flex 可变字体。
- https://m3.material.io/blog/building-with-m3-expressive — M3 Expressive 官方发布博客（2025-05-13），总览新组件、运动物理系统、强调排版与战术。

### 形状
- https://m3.material.io/styles/shape/overview-principles — M3 形状原则：35 个新形状、shape morph、圆角 scale 与"张力"美学。

### 动效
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

## 2. Expressive 与标准 M3 的视觉差异

以下差异均出自 m3.material.io 官方页面与发布博客的 "M3 Expressive update" 章节；未标注 [桌面适配] 的均为官方原文结论。

- **颜色 tonal**：Expressive 扩展配色范围以"锐化层级、澄清关键操作"，支持 vibrant 视觉样式（primary/secondary/tertiary 混排 + surface tone 层级）；动态色依旧可用，且颜色角色提供三档对比度 token。[官方]
- **形状 morph**：形状库新增 35 个形状与内置 morph 动画，方形↔圆形可平滑过渡；按钮按下/选中、菜单焦点切换、loading indicator 都靠 morph 表达状态。官方明确鼓励用锐角制造"张力"。[官方]
- **Vibrant 配色样式**：组件新增 standard/vibrant 两档视觉样式（菜单、工具栏等），vibrant 以 tertiary 为基色更突出、需克制使用；baseline 变体仍可用但不推荐用于新设计。[官方]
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
