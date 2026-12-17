# LabelForge 项目状态

更新：2026-12-17 15:00

## 2026-12-17 UI 汉化与桌面图标

- `crates/label-ui/src/main.rs`：菜单、工具栏、状态栏、左右面板、属性编辑器、批量打印/导出/打印对话框、空状态和状态提示全部改为中文；协议 `auto` 显示为“自动”，图片适应模式和形状类型显示中文。
- 新增 `assets/label-forge.png` / `assets/label-forge.ico`，窗口标题栏和桌面快捷方式使用自定义 LabelForge 图标。
- 桌面快捷方式：`D:\本机文件\桌面\LabelForge.lnk`，目标 `F:\AI Work\LabelForge\target\release\label-studio.exe`，工作目录为项目根目录。
- 验证：`cargo test -p label-ui` 20 passed；`cargo clippy -p label-ui --all-targets` 通过；release 构建通过，截图 `out/ui-zh-final.png`、`out/ui-zh-print2.png`、`out/ui-zh-batch2.png`。

## 2026-12-15 增量

### `.btw` 多 barcode / named substring 补丁
- `patch_native_barcode` 不再依赖 `runs()` 窗口猜测：literal 条码按 `BtwObject.values` 的精确偏移替换全部副本；数据源驱动的条码解析 `?? 80 FF FE FF` 双 name 记录（MFC `wOldClassTag`，class index 可变），定位 named substring 的 value CString 并做 UTF-16 补丁。
- `patch_native_text` 同样支持 named substring 驱动的文本对象（如 `Brand` / `Description`），literal 文本保持原有路径。
- barcode slot 选择改为按格式匹配（CODE128/CODE39/DATAMATRIX/PDF417/...），格式不符返回明确错误，不再静默把值写进错误类型的条码。
- `native-template-multi.btw` 替换为 BarTender 2022 `Format.SaveAs` 导出的真实模板（2 Text + 2 Barcode：Code128 + DataMatrix）；旧的不可打开结构试验模板已删除。
- `write_native_document` 在 2 Text / 2 Barcode 以内自动使用该多 slot 模板；内置模板导出时清空未使用的 barcode/text slot，避免模板原值被误打印。`--template` 路径默认保留未用 slot，交给调用方模板控制。
- BarTender 2022 R6 实机验证（COM `Formats.Open`）：
  - `out/final-2t2b-tl4.btw`：100×35 mm，2 Text + 2 Barcode；`Barcode 1 = BAR-1`、`Barcode 2 = BAR-0`，`OPENED`
  - `out/final-2b-aiag.btw`：AIAG_B-3 模板 2 个 barcode slot；`Barcode 2 = PART-XYZ`、`Barcode 3 = VSUP-777`，`OPENED`
- `cargo test -p label-btw`：21 passed（新增 `writes_named_substring_barcode_values`）。
- 实机验证汇总：`out/btw-multi-barcode-validation.md`。
- 2026-12-17 Text+2 Barcode 验证：`samples/btw-native-1t2b.json`（100×50 mm，1 Text + Code128 + DataMatrix）→ PNG 预览 `out/multi-1t2b-preview.png`、原生 BTW `out/final-1t2b.btw`（COM `OPENED`，Barcode 1/2 值正确）；Xprinter XP-D10 实机 RAW TSPL 打印 40,145 bytes，Windows 队列 job 2 `Complete 1/1`。

### `.btw` 全量导入/渲染验证（Xing4.1 调研，2026-12-17 复跑 + 渲染修复）
- `C:\Users\zheng\Downloads\btw-templates` 222 个未加密 `.btw`：`btw objects --design` 222/222；`btw import --objects` **139/222**；preview 导入 222/222；`render --png` **222/222（0 失败）**。
- 83 个 objects 导入失败全部是顶层无 Text/Barcode 设计对象（Signage 62 / EU Energy 12 / seagull Transparency 4 / Food 3 / GS1 Railroad 2），属预期；`vCard.btw` 已修复并可导入渲染。
- 2026-12-17 修复 4 个渲染失败：UPC-A 支持 BarTender 11 位 payload（自动补校验位）；条码数据源兼容 `Data Source`（带空格、标记在前）——Transparency_Label_3 / Transparency_UPC_Product_ID ×2 / POSTFIMA 全部 OK。
- 对比 2026-12-15：`import --objects` 138→139，`render --png` 214→222；无回归。
- 报告：`out/xing-btw-import-validation.md`（含复跑与渲染修复明细）；多 barcode donor 调研：`out/xing-btw-multi-donor.md`。

### `.btw` 设计对象 add/delete 调研（Spark X2.6 重跑）
- 本轮 Spark 子代理再次超时，调研由主进程独立完成并落盘 `out/spark-btw-add-delete.md`。
- **集合 count**：u16 LE 位于第一个设计类条目前 2 字节（`classPos - 2`）。ground truth 差分验证：2/3/4 对象文件的 count 与对象数一致；旧实验容器 `out/spark-btw/multi-template*` 等 count 未更新，非 ground truth。
- **添加**：`[old-class tag u16][完整 Serialize payload]` 插入设计集合末尾（下一个非设计类条目前），count +1。tag = `0x8000 | classPid`；`native-template.btw` 上 TextData=23(0x17)、BcC128Data=25(0x19)，与 UI 生成文件一致。
- **删除**：删除 `[tag + payload]`，count -1。CLI 往返验证：add-text/add-barcode → 3 对象，del-text/del-barcode → 2 对象，container 与源逐字节一致。
- **classPid 算法**：顺序扫描类条目，新类 +2（类+首对象），每个 `?? 80` 旧类引用 +1；对 native-template 与 UI 文件均命中 23/25。
- **剩余缺口**：BarTender COM 拒绝合成 add/delete（`含有一不期望的对象`）。根因已定位：BarTender 复制/删除时会重写每对象序列化元数据块（Barcode 克隆 +42 B、Text 克隆在部分文件 +40 B，含 16B 唯一 GUID 与源/类 PID 引用）。脚本已尝试追加类型块 + 随机 GUID，仍未通过；需完整反推元数据块字段语义后重验。
- 复现脚本：`out/spark-btw/adddelete.js`（`report`/`add-text`/`add-barcode`/`del-text`/`del-barcode`）。

### UI：MD3E + Liquid Glass
- `UiTokens` 新增 `glass_panel`、`glass_panel_strong`、`glass_canvas`、`glass_input`、`glass_stroke`、`glass_shadow`、三色 ambient blob token。
- 窗口底层绘制暖冷底洗 + 三块大尺寸半透明色斑；侧栏、右属性栏、菜单/工具栏/状态栏、对话框改为半透明磨砂面板、白色内描边与柔和阴影；输入框半透明填充；画布 pasteboard 改为半透明。
- 1280×720 与 2200×1300 截图：`out/ui-liquid-glass-1280d.png`、`out/ui-liquid-glass-wide.png`。
- `cargo test -p label-ui`：19 passed；`cargo clippy -p label-ui --all-targets` 无警告。
- 截图脚本 `out/capture-ui-printwindow.ps1` 增加 `-Width/-Height` 参数（默认 1280×720）。
- MiniMax M4 路由两次启动均无输出/超时（未改代码），本轮由主进程落地；详细记录：`out/ui-liquid-glass.md`。

## 2026-12-14 增量

### UI：Material 3 Expressive
- `UiTokens` 统一 M3 颜色角色（primary/secondary-container/surface-container-*）、状态层（hover 8% / pressed 10%）、形状（4/8/12/28/full）与字号（14/20、12/16、24/32）
- 顶部工具栏改为 M3 docked toolbar 分组；左面板 section header + 32–34px 列表行；右属性栏 96px 标签列 + 40px 输入框；状态栏 28px；批处理/对话框 28px 圆角
- 截图 `out/ui-m3-expressive-1280.png`（1280×720）与 `out/ui-m3-expressive.png`；`cargo build -p label-ui` 通过，`cargo test --workspace` 全绿
- 响应式收口：画布首帧按可用空间自动 Fit（1280×720 下 zoom≈0.86，整页可见），CANVAS 增加 Fit；左面板列表去掉 5 个内层固定高度滚动区，统一由外层滚动，7 个对象不再被裁；右栏 Variables 名称/值按可用宽度分配；状态栏按 info/success/warning/error 着色，warning 加深到 #7A4A00（对比度 >4.5:1）；锁定对象禁止选中；批处理预览高度上限 160px
- 复核截图 `out/ui-m3-expressive-1280-final2.png`；`cargo build -p label-ui`、`cargo test --workspace` 通过（label-btw 20、label-barcode 9、label-ui 9、workspace 其余全绿）
- MiniMax M4 UI 重构：响应式 docked toolbar（1280 双行、宽屏单行）、左面板 Objects/Library/Templates/Products 导航胶囊 + 单滚动、右栏 surface-container-high、固定标尺、网格在对象处断开、首帧 Fit、批处理对话框滚动 + 底部按钮固定、状态栏 info/success/warning/error 语义色、焦点环/禁用态/tooltip；截图 `out/ui-m3-expressive-1280-minimax.png`；`cargo fmt --check`、`cargo build -p label-ui`、`cargo test --workspace`、`cargo clippy -p label-ui --all-targets` 通过
- File → Import BTW objects… 调用原生对象导入（可编辑）；Import BTW preview… 保留扁平预览导入
- Release：`cargo build --release -p label-ui -p label-cli` → `target/release/label-studio.exe` 24M、`label.exe` 13M；release `btw import --objects` 冒烟通过

 ### `.btw` 未加密模板验证（2026-12-14）
- 使用 `C:\Users\zheng\Downloads\btw-templates` 的 222 个未加密 `.btw`（BarTender 2022 官方库 + Seagull 样例 + printenvoy）全量验证
- `BtwFile::parse` 增加无 `FF FE FF 00` 结束标记的新式文件头回退：以第一个 PNG 签名前的 4 字节长度前缀作为 `prefix_end`；此前 40 个文件报 “header end marker not found”，现在 **222/222** 通过 `label btw objects --design`
- 对象导入修复：空白条码值跳过（避免 `invalid barcode data`）；`Bc*QRCodeData` 映射为 `QrElement` 而非不支持的 `Barcode(format=QR)`
- 实机验证：用 `Package_Service_Code-Small.btw` 作 `--template` 导出 `samples/btw-native-simple.json` → `out/btw-template-export-Package_Service_Code-Small.btw`，BarTender COM `OPENED`，2 objects；新式头模板 `Master_Label.btw` 导入 11 个对象并渲染 1218×1218 PNG
- Code39 Full ASCII：`label-barcode` 增加 ASCII 0–127 → Code39 shift 序列映射（小写、符号、控制字符），`CODE39` 渲染不再拒绝 `Zip` 等混合大小写；`label-barcode` 9 tests passed
- 对象导入/渲染：`Package_Service_Code-Small` 2 objects → 812×356 PNG、`Databar` 4 objects → 132×102 PNG、`2x1_label` 1 QR → 406×203 PNG、`Transparency_Square` 1 object → 1311×1311 PNG；`vCard` 数据源 QR 用 preview-backed 导入 1605×1605 PNG。汇总 `out/btw-template-validation.md`
- 已知限制：vCard 等数据源驱动的 QR 对象没有可定位的简单值，`btw import --objects` 仍报无对象；使用 preview-backed `btw import` 可回读

### `.btw` 原生对象导入
- `label btw import --objects`：best-effort 从原生 MFC 容器恢复顶层 Text/Barcode 对象，转换为可编辑 `Document`；按参考点换算左上角坐标，识别常见 `Bc*Data` 条码 class（Code128/39/93/11、Codabar、EAN/UPC、ITF、DataMatrix、PDF417、MaxiCode、QR、Aztec），文本宽度/高度使用紧凑默认值；QR class 转为 `QrElement`，空白条码值跳过
- 验证：`native-template.btw` → 2 objects（`Sample Text` + Code128 `12345678`），渲染 `out/btw-native-import.png` 与预览接近；`native-template-datamatrix.btw` → DataMatrix `barcodes are fun :)` + 文本；`native-template-code39.btw` → PDF417 `Tracking` + CODE39；`cargo test -p label-btw` 20 passed、`cargo test --workspace` 全绿

## 目标

纯 Rust 编写，按功能矩阵 1:1 对齐 BarTender。不是 Tauri/WebView，也不是 Python 包装；UI、渲染、条码、打印全部 Rust。

## 位置

- 工程：`F:\AI Work\LabelForge`
- 文档：`docs/BARTENDER_FEATURE_MATRIX.md`、`docs/ARCHITECTURE.md`、`docs/UI_PLAN.md`
- 样例：`samples/product-label.json`（78×130 mm 产品标签）、`samples/rotation-variable-test.json`、`samples/datamatrix-test.json`、`samples/table-test.json`、`samples/databar-maxicode-test.json`、`samples/btw-native-simple.json`、`samples/btw-native-multi.json`、`samples/btw-native-1t2b.json`（1 Text + Code128 + DataMatrix）、`samples/btxml-test.xml`
- 输出：`out/`

## 2026-12-13 增量

### DPL（Datamax）
- `label-render::render_dpl` / `render_dpl_context`：整页 RGBA → 1-bit → 8-bit BMP（2 色调色板、bottom-up、行按 4 字节对齐）
- DPL 作业：`<STX>IDbLF` 下载图片到模块 D，`<STX>L/D11/P/H/Q/1Y.../E` 定位并打印；速度 1–6 映射 `A–F`，DENSITY 0–15 映射 heat `00–30`
- CLI `render --dpl`、`print/watch/reprint --protocol dpl`、打印机名含 Datamax/Honeywell 自动选 DPL
- UI：协议下拉与 File → Export DPL；HTTP `/render` 与门户格式新增 `dpl`（同时补上 `ipl`）

### `.btw` 容器
- 新 crate `label-btw`：解析 `\r\nBarTender Format File\r\n` / 真实文件 `\r\nBar Tender Format File\r\n` 头、`FF FE FF 00` 元数据结束标记、两个 little-endian 长度前缀 PNG、zlib 容器（`00 01` 前缀）
- `label btw inspect`：显示文件/前缀/预览/蒙版/容器大小、PNG pHYs 物理尺寸、版本提示
- `label btw extract`：输出 `prefix.bin`、`preview.png`、`mask.png`、`container.bin`（解压）、`container.raw`
- `label btw import --size WxH -o label.json`：优先回读 `BTWJSON/1` 内嵌文档（可编辑）；原生 BTW 默认把预览作为扁平图片标签导入（自包含 data URL）；`--objects` 为 best-effort 原生对象导入：顶层 Text/Barcode 转成可编辑元素（值、X/Y、旋转、锚点、常见条码格式），文本宽度/高度使用紧凑默认值
- `label btw objects [--json] [--limit N] [--design]`：恢复容器内 UTF-16LE（`FF FE FF` 长度前缀）与 ASCII 字符串、`Share Name`/`Screen Data`/嵌入命名子串、对象 section，以及公共对象头 X/Y（mils→mm）、旋转（quarter turns→deg）、参考点（TopLeft…BottomRight）、文本段落宽度/条码 bar height；本地化对象名（中文）也按 GUID 识别；`--design` 只列顶层 Text/Barcode 设计对象
- `label btw export --native`：用内置真实 MFC 模板（`assets/native-template.btw`）导出单 Text + Code128 原生对象图：替换文本/条码值、X/Y、锚点、段落宽度；条码宽度/高度暂用模板默认值（原生几何字段补丁在 BarTender 中会导致 MFC 反序列化失败，已禁用）；保留模板 MFC class/backref graph。Code39/DataMatrix/PDF417/MaxiCode/ITF 使用 BarTender `SaveAs` 导出的真实模板（`native-template-*.btw`）；`--template <BTW>` 按文档元素与模板对象位置就近匹配多个 Text/Barcode slot
- `label btw inspect` 同时显示对象模型字符串/命名子串/对象 section 计数
- `label btw export`：`Document` → PNG preview/mask + `BTWJSON/1` 文档模型，写真实 BTW 容器头/长度前缀/zlib；`btw import` 优先回读内嵌文档（可编辑），否则回退 preview
- 单元测试：合成 `.btw`（双 PNG + zlib 容器）解析、非 BTW 拒绝、页面尺寸解析、预览导入、UTF-16/ASCII 字符串恢复、命名子串配对、对象 section、公共几何头、空格文件头、预览 BTW 导出、内嵌文档往返、原生 Text+Code128 导出、Code39/DataMatrix 真实模板、多 Text/Code128 slot 映射（15/15）

### BTXML
- `label btxml <file>`：解析 `<XMLScript>/<Command>/<Print>`，读取 `<Format>`（相对路径按 BTXML 所在目录）、`<PrintSetup><Printer>/<IdenticalCopiesOfLabel>/<NumberSerializedLabels>`、`<NamedSubString Name=""><Value>`
- `Format` 可为 `.json/.lbl`，也可为 `.btw`（自动使用 `label-btw` 预览扁平导入）
- 支持 `--dry-run --out-dir`、`--protocol`、`--printer`、`--dpi`、`--copies`；多 `<Command>` 依次输出多个作业

### ZPL 原生
- `label-render::render_zpl` 改为原生命令路径：`^A0` 文本、`^BC/^B3/^BA/^B1/^BK/^BE/^B8/^BU/^B2` 条码、`^BQ` QR、`^GB/^GE` 形状
- 2D 原生：`^BXN` DataMatrix（ECC200）、`^B7N` PDF417、`^BDm,1,1` MaxiCode（mode 2–6，默认 4）；GS1 DataMatrix/Aztec 仍走 `^GFA` 回退
- 原生文本使用 `^FB` 处理换行/对齐/内边距和垂直位置；CJK、粗体/斜体、旋转/翻转、富文本、图片、表格、路径及不支持的条码格式自动进入 `^GFA` 全页回退层
- `render_zpl_context` 批处理同样走原生路径并解析 `{变量}/{COUNTER}`；DPL/BTXML/HTTP 原有调用无需改动
- 新增 5 个 ZPL 测试：原生文本/条码/QR/形状、DataMatrix/PDF417/MaxiCode、CJK 回退、旋转回退、批处理变量替换

### UI Batch print
- File → Batch print 与工具栏 `Batch…` 打开原生对话框
- 数据源：CSV/XLSX/XLS 文件或当前 Products 面板已加载行；`calamine 0.40` 读取首个工作表
- 行表：列头、逐行复选框、Select all/Clear、行标签；份数 1–999、协议 auto/tspl/zpl/epl/cpcl/ipl/dpl、打印机下拉
- Preview：按选中行套用变量后 203dpi 渲染，显示在对话框内（约 360px 宽，保持比例）
- Print selected：逐行应用变量、按协议生成作业、按份数写入 `^PQ`/`PRINT` 等份数字段后发送；成功/失败计数回写状态栏

## 当前完成（M0 + M1 基础）

### 文档模型
- 毫米单位 `f64`；页面、元素、变量；兼容 LabelPrint Studio `.lbl` JSON
- 元素：text、shape、line、barcode、qr、image、path
- 变量 `{name}` 在 text/barcode/QR 渲染时替换
- 元素旋转（任意角度，全页透明层合成）

### 条码/二维码
- 1D：Code128、Code39、Code93、Code11、Codabar、EAN-13、EAN-8、UPC-A、ITF
- 2D：QR（L/M/Q/H）、DataMatrix（ECC200）、GS1 DataMatrix、PDF417、Aztec
- 依赖：`barcoders 2.0`、`qrcode 0.15`、`datamatrix 0.3`、`rxing 0.9`（PDF417/Aztec）
- GS1 AI 解析/GTIN-14 校验：`label gs1 "010123...10ABC"`

### 渲染/导出
- `tiny-skia 0.12` + `cosmic-text 0.19`
- 直接按 203/300/600 dpi 渲染，不经过屏幕缩放；`Renderer` 复用字体库与字形缓存，批量不重复加载字体
- PNG（RGBA）、PDF（指定 dpi 栅格嵌入）、TSPL 1-bit 作业
- 文字：中文/英文、字体回退、粗体/斜体/下划线、对齐、行距、内边距
- 图片：PNG/JPEG、data URL、文件路径、缩放

### 打印
- Windows RAW spooler：`OpenPrinterW`/`StartDocPrinterW`/`WritePrinter`
- TCP 9100：网络热敏打印机
- Windows GDI 驱动打印：`DocumentPropertiesW` 自定义 DEVMODE 纸张（偏移 72..84），`CreateDCW`/`StartDocW`/`StretchDIBits`，1-bit DIB
- CLI `label print --printer ...` / `--host ...` / `--driver` / `--copies`; `label printers` 枚举队列并标记 Windows 默认打印机；TSPL 自动优先 Xprinter/TSC/Zebra 标签机

### 批量数据
- CSV：`--csv samples/products.csv`，按表头映射 `{变量}`
- Excel：`--xlsx file.xlsx`，读第一个工作表；`--out-dir` 输出每行 PNG
- SQLite：`--sqlite file.db --table labels`，按列名映射 `{变量}`
- 序列号：`--serial-start 100 --serial-step 2 --serial-field SERIAL`，按行注入递增号
- 已验证 CSV 3 行输出 `out/batch/0001.png` ... `0003.png`；100 行 debug 批量约 39.7s（含字体缓存）
- `samples/serial-test.json` + `--serial-start 100 --serial-step 2` 输出 `out/serial-batch/0001.png`（序号 100）

### 标签库/版本/打印历史
- `label-store`：`library/` 文件库、`versions/<uid>/` 快照、`history.jsonl` 打印记录
- CLI `label store --root data list` / `save` / `versions <uid>` / `history`

### 2026-12-11 增量（M1 设计器 + M2 表达式）

基线 UI（`eframe/egui` 原生窗、工具栏、对象列表、属性栏、画布缩放/滚动、Ctrl+S/Z/Y）沿用 12-10 版本；本次增量如下。

#### 表达式引擎 `label-core::expr`
- `{name}` 变量；大小写不敏感回退；未知占位符保留原样
- 转换：`upper`、`lower`、`trim`、`left:N`、`right:N`、`mid:start:len`（1 基）
- 校验位：`mod10`（GS1）、`mod43`（Code 39）
- 日期/时间：`{DATE}`、`{DATE:yyyy-MM-dd}`、`{TIME:HH:mm:ss}`；偏移 `{DATE+1d:...}`、`{DATE-2w:...}`、`{DATE+3m:...}`、`{DATE+1y:...}`
- 计数器：`{COUNTER}`、`{COUNTER:100}`、`{COUNTER:100:5}`，按批量行号递增
- Windows/BarTender 日期 token 与 chrono `%` 格式均支持；整批渲染共用同一时钟快照
- 文档变量作为默认值，CSV/Excel/SQLite 行值覆盖；之前批量会丢文档变量，本次修复

#### CLI
- `label expr "<text>" [--set NAME=VALUE] [--row N] [--now "..."]` 调试表达式
- `render` / `print` 新增 `--set NAME=VALUE`（可重复），覆盖或新增文档变量
- `render` / `print` 新增 `--master master.json`：母版页元素先绘制、变量合并、尺寸必须一致
- `render --zpl out.zpl` 生成 ZPL 原生文本/条码/QR/形状作业（复杂元素 `^GFA` 回退）；`print --protocol tspl|zpl`，Zebra 队列自动选 ZPL
- `print --csv/--xlsx/--sqlite` 变数据批量打印：每行一个 TSPL/ZPL 作业，支持 `--sheet`、`--query`、`--serial-*`、`--copies`；`--dry-run --out-dir` 只写作业文件便于核对
- Excel `--sheet <索引|名称>` 选择工作表（0 基索引或大小写不敏感名称）
- SQLite `--query "SELECT ... WHERE ... ORDER BY ..."` 自定义查询/过滤/排序（覆盖 `--table`）
- ODBC `--odbc "<connection string>" --query "SELECT ..."`：任意 ODBC 数据源按行渲染；已用 Microsoft Access Text Driver 实测
- `label serve --host 127.0.0.1 --port 7780 [--template ...] [--token ...]`：GET `/` Web Print 表单、GET `/health`、POST `/render`、POST `/render-form`；format 支持 png/zpl/tspl；设置 token 后 POST 需 `Authorization: Bearer ...`
- `label watch --dir incoming --template label.json --out-dir out/watch [--once]`：轮询新 CSV/XLSX，按行渲染 PNG；`--printer`/`--dry-run` + `--protocol tspl|zpl` 触发打印或写作业
- `label epc <GTIN-14> --company-prefix ... --serial ... [--filter 0..7]`：SGTIN-96 EPC 编码（hex/URI/partition）
- `render --zpl ... --rfid <EPC hex>` / `print --protocol zpl --rfid ...`：ZPL `^RFW,H^FD<hex>^FS` 写标签；仅单张 ZPL

#### 原生 UI（M1）
- 多选：Shift/Ctrl+单击、Ctrl+A、Esc、画布框选；组内成员自动一起选中
- 成组/取消成组（`ElementBase.group`，持久化 `grp-N`）
- 对齐（左/中/右/上/中/下）、水平/垂直等距分布、翻转 H/V（`flipH`/`flipV`）
- 层级顺序：Front/Back/Up/Down；Delete 删除多选
- 图层面板：可见/锁定复选框；隐藏和锁定对象不参与画布命中
- 网格覆盖、毫米标尺、吸附（页面边界/中心/其他对象边缘/网格）
- 选择框与 8 个缩放控制点；单/多选按包围盒等比缩放
- 方向键微移 0.1 mm，Shift+方向键 1 mm
- 编辑后 `request_repaint`，避免拖拽结束预览/属性停留在上一帧
- 文档面板变量编辑器：增删改变量，`{NAME}` 提示
- 图片属性：fit `fill/contain/cover`、opacity、归一化 crop；渲染按源图等比缩放/居中裁切
- 文本属性：`Fit` 自动缩小字号适配内框、`Wrap` 开关
- 标签库面板：`Save current` 保存到 `data/library`，列表点击加载；File → Recover autosave
- 模板面板：`Save as template` 保存到 `data/templates`，列表点击插入（元素、变量合并、自动成组）
- 母版页：CLI `--master`；UI Document 面板 `Set master…` / `Clear`，预览/导出/打印自动合并，保存仍只写标签本体
- 产品库：自动加载 `data/products.csv`（或 Load CSV…），点击产品行把列值套到同名变量
- 原生文件对话框（rfd）：Open / Save As / Export PNG/PDF/ZPL；Ctrl+O、Ctrl+Shift+S；Batch print 支持 CSV/XLSX
- 打印队列：`label queue` 列出发送中作业、`label cancel <id>` 取消（Windows EnumJobsW/SetJobW）
- 自动保存：编辑后每 2 秒写 `out/autosave.json`
- File → Export ZPL；File → Batch print（行勾选/份数/协议/预览/发送）；Zebra 打印机自动发送 ZPL

#### 渲染/打印
- `render_zpl`：原生 `^A0/^BC/^BQ/^GB` + `^GFA` 回退；`^XA/^CI28/^PW/^LL/^LH/^PQ/^XZ`
- 批量 PNG 使用 `Renderer::render_context`，每批共用同一时钟快照，`{COUNTER}` 按行递增
- ZPL 原生作业已用 Labelary 8dpmm 渲染验证；实机 Zebra 出纸待测

### 原生打印协议
- `label-render` 新增 EPL2（Eltron `GW` 位图，1=白/0=黑）与 CPCL（Zebra mobile `EG` 十六进制位图，1=黑）作业生成
- `label render --epl job.epl`、`--cpcl job.cpcl`；`print --protocol tspl|zpl|epl|cpcl`
- 打印机名自动识别：Zebra 桌面 → ZPL、Zebra QL/mobile/Cameo → CPCL、Argox/Godex/Sato/Citizen → EPL2、其余 → TSPL
- 位图负载实测：同一标签 78×1039 点，TSPL 与 EPL2 字节完全一致，EPL2 与 CPCL 互为按位取反（协议极性符合规范）
<!-- [RECOVERED-GAP-A] 最终文档约第 117-159 行的 2026-12-12 增量小节（含中间态记录到的标题行 ### UI 视觉）在会话日志中没有正文输出，无法重建。 -->
- 渲染按列宽自动分配或缩放，表头行填充、网格线、变量单元格解析
- UI 工具栏 `+ Table`；属性面板可编辑列标题/列宽、行单元格，支持 +Column/+Row
- 样例 `samples/table-test.json`，输出 `out/table-test.png`
- `label queue --watch --interval N`：轮询 Windows 队列，仅在作业状态/页数变化时重绘

### 服务/安全
- `label serve --token viewer:... --token operator:... --token admin:...`：viewer 只读，operator 可渲染，admin 可读 `GET /audit`
- HTTPS：`--tls-cert` + `--tls-key`（PEM，Rustls），自签证书测试通过
- 门户 `/render-form` 支持 token 输入；JSON `/render` 支持 `"token"` 字段或 Bearer
- 审计：每次渲染写 `data/audit.jsonl`；`label store audit` / admin `GET /audit`

### 组件库
- `label-store` 新增 `components/*.cmp`：选中对象保存为组件，UI Components 面板一键插入（保留相对坐标、自动成组）
- 组件存储往返测试：2 个元素保存/加载一致

## 构建/运行

```powershell
$env:RUSTUP_HOME = "D:\AI\DevTools\rust\rustup"
$env:CARGO_HOME = "D:\AI\DevTools\rust\cargo"
$env:Path = "D:\AI\DevTools\rust\cargo\bin;" + $env:Path
Set-Location "F:\AI Work\LabelForge"
cargo build --workspace
cargo run -p label-ui -- samples\product-label.json
```

验证命令：

```powershell
cargo run -q -p label-cli -- render samples\product-label.json --png out\product-label.png --pdf out\product-label.pdf --tspl out\product-label.tspl --dpi 203
cargo run -q -p label-cli -- render samples\rotation-variable-test.json --csv samples\products.csv --out-dir out\batch --dpi 203
cargo run -q -p label-cli -- render samples\datamatrix-test.json --png out\datamatrix-test.png --dpi 203
```

## 验证状态（2026-12-13）

- `cargo check --workspace`、`cargo fmt --check`、`cargo clippy --workspace --all-targets` 通过；`cargo test --workspace` 通过（label-barcode 8、label-btw 15、label-render 7、label-ui 1）
- DPL：`render samples/product-label.json --dpl out/product-label.dpl --dpi 203` → 648444 bytes；头部 `02 49 44 62 4C 46 0D`（`<STX>IDbLF\r`）+ `BM`，BMP 624×1039×8bpp，648398 bytes；作业尾 `02 4C 0D ... 45 0D`
- DPL 300dpi：`out/product-label-300.dpl` 1419372 bytes，BMP 936×1559
- ZPL 原生：`render samples/product-label.json --zpl out/product-label.zpl` → 162288 bytes；Labelary 8dpmm 渲染 200 PNG 623×1039，图片核对中文/QR/条码/边框正确
- ZPL 纯原生：`out/ascii-label2.json`（ASCII 文本、无旋转）→ 376 bytes、0 个 `^GFA`，Labelary 200 PNG 623×1039
- ZPL 2D 原生：`datamatrix-test.zpl` 99 bytes（`^BXN,7,200`）、`pdf417-aztec-test.zpl` 56122 bytes（`^B7N,7,3`，Aztec 回退）、`databar-maxicode-test.zpl` 96110 bytes（`^BD4,1,1`）；Labelary 全部 HTTP 200，PNG 319×239 / 559×399 / 799×479
- BTW：`btw inspect out/btw-fixture.btw` → preview/mask 320×240、container 67 bytes（71 stored, zlib）、object model 1 个 ASCII 字符串；`btw objects --json` 输出结构化字符串；`btw extract` 5 个文件；`btw import --size 60x40` + `render` → `out/btw-import.png` 480×320
- BTW 真实样本（Spark 下载）：`btw inspect out/btw-research/Sample_Doc1.btw` → preview 620×620、container 36529 bytes、360 strings（347 utf16/13 ascii）、22 object sections；`btw objects --json` 输出完整对象字符串表
- BTW 几何：`Text 1` → (50.77,21.77) mm rot=0 ref=TopCenter；`Barcode 1` → (50.80,45.82) mm rot=0 ref=TopCenter；`Box 1` → (35.51,18.31) mm rot=0 ref=TopLeft
- BTW 导出：`btw export samples/product-label.json --output out/product-label-export.btw --dpi 203` → 80333 bytes；`btw inspect` 回读 preview 624×1039、`BTWJSON/1` container 2468 bytes；`btw import` 回读 7 elements / 78×130 mm 可编辑文档
- BTW 原生导出（BarTender 2022 R6 实机）：`btw export samples/btw-native-simple.json --output out/bt-open-simple2.btw --dpi 203 --native`；`cscript out/bt-objects.vbs` → `OPENED`，对象 `Text 1 = Native Text`、`Barcode 1 = NEW123`，X/Y 为补丁后的 mm 坐标
- BTW Code39 原生（真实模板）：`btw export samples/btw-native-code39.json --output out/bt-open-code39-real2.btw --dpi 203 --native`；BarTender COM `OPENED`，`btw objects` 读到 `Code 39` / `CODE39-123`
- BTW DataMatrix 原生（真实模板）：`btw export samples/btw-native-datamatrix.json --output out/bt-open-dm2.btw --dpi 203 --native`；BarTender COM `OPENED`，`Barcode 2 = DM123`
- BTW 多对象原生：`btw export samples/btw-native-multi.json --output out/bt-open-multi-real2.btw --dpi 203 --native --template crates/label-btw/assets/native-template-code39.btw`；BarTender COM `OPENED`，对象数 12；2026-12-15 起 `native-template-multi.btw` 已替换为真实可打开的 2 Text/2 Barcode 模板
- UI：`cargo build -p label-ui` 通过；截图 `out/ui-dpl-btw-main.png`、`out/ui-file-menu.png` 显示 File → Import BTW preview 与 Export DPL
- UI Batch：截图 `out/ui-batch-main.png`、`out/ui-batch-dialog.png`、`out/ui-batch-preview.png`：工具栏 Batch… 打开对话框、加载 3 行 products、Preview 显示 KCD-102N 变量套用后的标签
- BTXML：`btxml samples/btxml-test.xml --dry-run --protocol zpl` → 4 个作业（Job1 3 个序列 × `^PQ2`，Job2 1 个 `^PQ1`）；`--protocol dpl` → 3×153708 + 1×648444 bytes；`Format=../out/btw-fixture.btw` → TSPL 9743 bytes

## 验证状态（2026-12-12）

- `cargo check --workspace`、`cargo fmt --check`、`cargo clippy --workspace --all-targets` 通过
- EPL2/CPCL 位图：`out/product-label.epl` 81090 bytes、`out/product-label.cpcl` 162150 bytes；TSPL/EPL2 负载 81042 bytes 完全一致，EPL2 与 CPCL 逐字节按位取反
- XML：`render --xml samples/products.xml --out-dir out/xml-batch` 输出 3 页；首行与 `--set MODEL=KCD-102N` 的 PNG SHA-256 一致（`c4673909…`）；嵌套记录 2 页
- 批量作业：`print --xml samples/products.xml --dry-run --protocol epl` 输出 3 个 19246-byte EPL 作业；3 条 history 记录包含逐行 `values`
- 重打：单张 ZPL `out/tcp-job2.bin` 与 `reprint 1 --dry-run` 输出 SHA-256 完全一致（`9889b41f…`）；3 行批量 EPL 三份重打均与原始 TCP 接收字节一致
- TCP：本地 `127.0.0.1:19124` 接收 38455 bytes，`data/history.jsonl` 写入 source/protocol/values
- Web：`GET /templates` 2 个库标签；`POST /render` 用库名渲染与 CLI SHA-256 一致（`fbb8c7f4…`）；`/health` templates=2；坏模板 400 且写 `data/audit.jsonl`
- HTTP 格式：PNG/ZPL/TSPL/EPL/CPCL；EPL 81090 bytes、CPCL 162150 bytes
- 文件监视：`--once` 处理 3 行 CSV；常驻模式投放 `drop.csv` 后稳定检测并输出 3 页
- UDI：合法数据 `udi: valid` exit 0；非法日期 `udi: AI (11) date is invalid: 261301` exit 1
- UI：`cargo build -p label-ui` 通过；截图 `out/ui-redesign-final.png` 显示浅色商用主题、分组工具栏、全宽状态栏；中文文档名正常
- 打印协议 UI：工具栏协议下拉 auto/tspl/zpl/epl/cpcl/ipl；File → Export EPL2/CPCL/IPL
- GS1 DataBar / MaxiCode：`render samples/databar-maxicode-test.json --png out/databar-maxicode-test.png` 输出 800×480；DataBar Omni/Limited/Expanded 与 MaxiCode 均绘制
- 表格对象：`render samples/table-test.json --png out/table-test.png` 输出 720×480，表头/列宽/网格/变量单元格正确
- 队列：`label queue --printer "Xprinter XP-D10" --watch --interval 1` 输出 `no queued jobs` 后按间隔轮询
- 角色：无 token 401；viewer 渲染 403；operator 渲染 200；operator `GET /audit` 403；admin `GET /audit` 200
- TLS：自签证书 `--tls-cert/--tls-key` 启动 HTTPS；`GET /health` 200、operator `POST /render` 200 image/png
- TSPL RFID：`render --tspl out/tspl-rfid.tspl --rfid 112233...BBCC` 作业含 `RFID WRITE "EPC", 0, "..."`，19392 bytes
- 组件：`Store` 保存/加载 2 个元素往返一致；UI Components 面板可保存选中对象并插入

## 验证状态（2026-12-11）

- `cargo check --workspace` 通过；`cargo build -p label-ui -p label-cli` 通过；`cargo fmt --check`、`cargo clippy --workspace --all-targets` 无警告
- Release：`cargo build --release -p label-ui -p label-cli` → `target/release/label-studio.exe` 20M、`label.exe` 9.7M；release 与 debug 渲染 `text-fit`/`image-fit`/`master` 的 SHA-256 完全一致
- release 冒烟：ODBC 3 页、`epc` 参考向量、`queue` 无作业、UI 启动 5 秒 `responding=True`
- ODBC：`--odbc "Driver={Microsoft Access Text Driver (*.txt, *.csv)};Dbq=...\out\watch-in;Extensions=csv;" --query 'SELECT * FROM "products.csv"'` → `out/odbc-batch/0001..0003.png`，首行模型 KCD-102N
- RFID 写入：`render rotation-variable-test.json --zpl out/rfid-test.zpl --rfid 3074257BF7194E4000003039` 作业含 `^RFW,H^FD3074257BF7194E4000003039^FS`；奇数长度 EPC → `EPC must be an even-length hex string`
- SGTIN-96：`epc 80614141123458 --company-prefix 0614141 --serial 12345 --filter 3` → `3074257BF7194E4000003039`，URI `urn:epc:tag:sgtin-96:3.0614141.812345.12345`，partition 5；错误校验位返回 `GTIN-14 check digit is invalid`
- 文件监视：`watch --once` 处理 `out/watch-in/products.csv` → `out/watch-out/products/0001..0003.png`；常驻 watcher 启动后投放 `drop1.csv`，1 秒轮询内生成 `out/watch-live-out/drop1/0001..0003.png`；`--dry-run --protocol zpl --copies 2` → `out/watch-jobs/products/0001..0003.zpl`，SHA-256 不同、尾部 `^PQ2`
- 文件对话框：`out/ui-open-dialog-full.png` 显示原生“打开”对话框（Label JSON 过滤器、路径输入）；`out/ui-templates.png` 显示 Library/Templates 面板
- 母版页：`render rotation-variable-test.json --master out/master-test.json` → `out/master-render.png` 显示红色边框与 MASTER PAGE（变量合并）；60×40 母版套 78×130 标签时返回尺寸不匹配错误
- UI 母版：启动 `label-studio rotation-variable-test.json master-test.json`，画布显示母版边框/文字、Document 面板显示 master 路径；Ctrl+S 后 JSON 仍只有 3 个标签元素和 MODEL 变量（`out/ui-master-test.json`，截图 `out/ui-master.png`）
- 产品库：`data/products.csv` 自动加载为 3 行（KCD-102N/KCD-101B/KCD10-202R）；点击第二行后 Ctrl+S，JSON 变量 `MODEL=KCD-101B`（`out/ui-product-test.json`，截图 `out/ui-products.png`）
- 模板插入：product-label 7 对象 + 旋转模板 3 对象 → 10 对象，变量合并 `MODEL`，插入元素成组 `grp-1`（`out/ui-template-test.json`）
- 打印队列：`queue --printer "Xprinter XP-D10"` 与 Pantum 均返回 `no queued jobs`；非法 job 999999 取消返回 Windows error 87
- API token：`serve --token secret123`；无 Authorization POST → 401 `{"error":"unauthorized"}`；带 `Authorization: Bearer secret123` → 200，PNG 与 CLI `--set MODEL=TOKEN` SHA-256 一致（`out/api-token.png` / `out/api-token-cli.png`）；GET `/` 保持 200
- Web Print：GET `/` → `out/portal.html` 含表单（action `/render-form`）；表单提交 `MODEL=PORTAL` 的 PNG 与 CLI `--set MODEL=PORTAL` SHA-256 一致（`out/api-form.png`）；`values=notjson` → 400
- HTTP API：`serve --template samples/rotation-variable-test.json`；`/health` → `{"status":"ok","version":"0.1.0"}`；POST `/render` values `MODEL=API-TEST` 的 PNG 与 CLI `--set MODEL=API-TEST` SHA-256 完全一致（`out/api-test.png` / `out/api-cli.png`）；ZPL 162140 bytes；坏 JSON → 400
- HTTP fallback：请求不带 `template` 时使用 `--template`，PNG 与 CLI `--set MODEL=FALLBACK` SHA-256 一致；GET `/render` → 404
- 回归：DataMatrix/PDF417+Aztec/GS1/旋转 CSV 3 行/序列号样例全部渲染通过；`gs1 0101234567890128` → `gtin14_ok=true`；打印机枚举正常
- 表达式：`label expr 'Date {DATE:yyyy-MM-dd} +1w {DATE+1w:yyyy-MM-dd} Time {TIME:HH:mm:ss} Counter {COUNTER:100:5}' --row 3 --now '2026-12-11 09:55:00'` → `2026-12-11`、`2026-12-18`、`09:55:00`、`115`
- 校验位/转换：`{CODE|mod10}` = `12345678901231`，`{TXT|upper|left:3}` = `ABC`，未知 `{MISSING}` 保留
- 单张 `out/expressions-test.png` 640×400 @203dpi；CSV 3 行 `out/expr-batch/0001..0003.png`，批次 100/105/110、序列 500/501/502、行号 1/2/3
- `--set NAME=zheng --set CODE=42` → 名称 `ZHENG`、校验 `420`（`out/expressions-set.png`）
- ZPL：`out/product-label.zpl` 162140 bytes，头 `^XA/^PW624/^LL1039/^GFA,81042,81042,78,`，尾 `^PQ1/^XZ`
- UI：Ctrl+A 多选 7 对象；QR+条码成组显示 `[G]`，对齐左后 QR x=26→7，Ctrl+S 保存 JSON 中 `group=grp-1`、`qr.x=7.0`（`out/ui-save-test.json`）
- UI 截图：`out/ui-m1-all.png`（多选+Arrange）、`out/ui-m1-grouped.png`（成组）、`out/probe-align-185.png`（对齐）、`out/ui-variables.png`（变量编辑器）
- 框选：`out/ui-marquee-drag.png` 显示蓝色框选区域，`out/ui-marquee-selected.png` 选中 QR
- 翻转：`out/flip-test.png` 右侧 `flipH` 文本镜像（ABC 123 → 反序镜像）
- 缩放控制点：`out/ui-resize-handles.png` 显示 8 个控制点；拖右中控制点后 QR `w` 14→22.723 mm，Ctrl+S 持久化（`out/ui-resize-test.json`）
- 图片 fit：`out/image-fit-test.png` 三栏分别为 fill（拉伸）、contain（上下留白居中）、cover（等比放大居中裁切，opacity 0.6）
- 文本 fit：`out/text-fit-test.png` 上栏未启用只显示 AUTOFIT（其余裁掉），下栏启用后完整显示 AUTOFIT 1234567890
- 批量打印：`print --csv ... --dry-run --out-dir out/jobs --serial-start 500 --protocol zpl --copies 2` → 3 个 64055-byte ZPL，SHA-256 各不相同，尾部 `^PQ2`；TSPL 版本 `out/jobs-tspl/*.tspl` 尾部 `PRINT 2,1`；`--driver --csv` 正确报错拒绝
- 库/自动保存：`out/ui-library.png` 显示 `data/library` 两项；点击“表达式与计数器测试”加载成功（`out/ui-library-loaded.png`，状态 `Loaded ... from library`，路径切到 data\library\...）；方向键微移后 2 秒生成 `out/autosave.json`，`t-date.x=4.1`
- 批量打印源：`--xlsx samples/multisheet.xlsx --sheet Second` → `out/jobs-xlsx/0001.zpl`；`--sqlite out/query-test.db --query ...` → `out/jobs-sqlite/0001..0002.zpl`；六个作业 SHA-256 两两不同
- Excel 多工作表：`--sheet First` → `out/xlsx-first/0001.png` 显示 SHEET-ONE；`--sheet 1` → `out/xlsx-second/0001.png` 显示 SHEET-TWO；不存在的名称报错并列出 `["First","Second"]`
- SQLite 查询：`--query 'SELECT MODEL, SN FROM labels WHERE SN >= 200 ORDER BY SN DESC'` → `out/sqlite-query/0001.png` MODEL-C、`0002.png` MODEL-B；`--query` 无 `--sqlite` 时报错

## 验证状态（2026-12-10）

- `cargo check --workspace` 通过（label-core/label-barcode/label-render/label-print/label-ui/label-cli）
- `cargo build -p label-ui` 通过；原生窗口截图 `out/ui-final.png` 显示正常
- 78×130 mm 产品标签：PNG 624×1039 @203dpi、PDF 78×130mm、TSPL 81187 bytes
- 旋转 12°/90° + `{MODEL}` 变量替换：输出 `out/rotation-test.png`、`out/batch/0001-0003.png`
- DataMatrix：输出 `out/datamatrix-test.png`
- PDF417 + Aztec：输出 `out/pdf417-aztec-test.png`
- GS1-128 + GS1 DataMatrix：输出 `out/gs1-test.png`
- 打印机枚举：Xprinter XP-D10（USB001，Normal）、Pantum M6200W、Microsoft Print to PDF；`label printers` 可列默认标记
- UI 默认优先选择 Xprinter/TSC/Zebra 标签机；CLI TSPL 自动优先标签机，避免把 TSPL 发给激光打印机
- GDI 打印代码已编译；Xprinter 在线，但未做实际出纸测试（避免擅自消耗标签）

## 关键缺口（按 1:1 目标）

- `.btw` 导入（容器/预览/扁平导入、字符串/命名子串/对象 section、公共 X/Y/旋转/参考点已完成；原生导出内置单 Text+Code128，Code39/DataMatrix/PDF417/MaxiCode/ITF 使用真实模板，`--template` 可扩展多对象；任意对象增删、EAN/UPC/Codabar/QR 与文本/条码宽高仍需补全；BarTender 2022 R6 实机已 OPENED 验证单 Text/Code128、Code39、DataMatrix、多对象模板）
- GS1 复合码/条码 HRI 细化（MaxiCode、GS1 DataBar、UDI 校验已完成）
- TSPL RFID 写入、ISO 15693（SGTIN-96 编码 + ZPL `^RFW,H` 已支持）
- ODBC 写入/参数化、SQL Server 实例联调（读取已支持 ODBC 连接串）
- ZPL 原生文本/常见 1D/QR/形状/DataMatrix/PDF417/MaxiCode 已完成；GS1 DataMatrix/Aztec/DataBar 等仍走 `^GFA` 回退
- Windows 打印驱动实机校准、队列实时状态（逐字节重打已完成）
- UI：产品库多表/图片分类、组件模板库
- System Database/权限/角色/审计策略（Web Print 模板库与审计日志已完成）
- System Database 用户/策略（API 角色、HTTPS、审计日志已完成）