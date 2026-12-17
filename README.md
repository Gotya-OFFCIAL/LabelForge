# LabelForge

纯 Rust 的标签设计与打印系统，目标是按功能矩阵 1:1 对齐 BarTender。

当前是 M0–M3 可运行核心，不是最终完成品：

- `label-core`：毫米单位的文档模型，兼容 LabelPrint Studio 的 `.lbl` JSON（page/elements/variables）；对象含文本、形状、线、条码、QR、图片、路径、表格（表头/列宽/网格/变量单元格）；表达式引擎支持日期/时间、计数器、转换和校验位
- `label-barcode`：Code128、Code39、Code93、Code11、Codabar、EAN-13、EAN-8、UPC-A、ITF、GS1-128、GS1 DataBar（Omni/Limited/Stacked/Expanded）、QR、DataMatrix、GS1 DataMatrix、PDF417、Aztec、MaxiCode
- `label-render`：tiny-skia + cosmic-text 直接渲染到 203/300/600 dpi；支持元素旋转/翻转、文本 wrap/fit、富文本 `<b>/<i>/<u>`、图片 fill/contain/cover/crop/opacity、变量/表达式替换；输出 RGBA PNG、PDF、TSPL 1-bit、ZPL 原生 `^A0/^BC/^BQ/^BX/^B7/^BD/^GB`（DataMatrix/PDF417/MaxiCode 与 CJK/复杂元素回退策略）、EPL2 `GW`、CPCL `EG`、IPL Direct Graphics、DPL 8-bit BMP 作业
- `label-btw`：BarTender `.btw` 容器读取（文件头 + 2 个 PNG 预览 + zlib 容器）；支持 inspect/extract、对象模型字符串/命名子串/对象 section + 公共几何头（X/Y mils、旋转、参考点、文本段宽/条码高）恢复（`btw objects [--json]`）、预览扁平导入、`btw export` 预览+JSON 文档模型，以及 `btw export --native` 原生 MFC 导出（内置单 Text+Code128；`--template` 可映射多 Text/Barcode slot，支持 literal 与 named substring 数据源值补丁，并按条码格式选择 slot）
- `label-print`：Windows RAW spooler（`StartDocPrinter`/`WritePrinter`）+ TCP 9100 + GDI 驱动打印（custom DEVMODE）
- `label-ui`：原生 egui 设计器，多选/框选/成组、对齐/分布/翻转、层级顺序、网格/标尺/吸附、变量编辑器、标签库/模板/组件/产品面板、母版页、原生文件对话框、自动保存恢复、File → Batch print 批处理（CSV/XLSX、行勾选、单行预览、按协议批量发送）；浅色商用主题、分组工具栏、全宽状态栏、中文 UI 字体；画布与打印共用同一场景
- `label-store`：文件标签库、版本快照、组件库、打印历史（JSONL）、HTTP 渲染审计日志（JSONL）
- `label-cli`：`render` / `print` / `printers` / `queue --watch` / `cancel` / `reprint` / `store` / `gs1` / `udi` / `epc` / `expr` / `serve` / `watch` / `inspect` / `btw` / `btxml`

## 构建

本机 Rust 工具链在 `D:\AI\DevTools\rust`。在 PowerShell 中：

```powershell
$env:RUSTUP_HOME = "D:\AI\DevTools\rust\rustup"
$env:CARGO_HOME = "D:\AI\DevTools\rust\cargo"
$env:Path = "D:\AI\DevTools\rust\cargo\bin;" + $env:Path
Set-Location "F:\AI Work\LabelForge"
cargo build --workspace
```

## 运行

```powershell
# 渲染样例标签
cargo run -p label-cli -- render samples\product-label.json `
  --png out\product-label.png --pdf out\product-label.pdf --tspl out\product-label.tspl --dpi 203

# 表格对象：表头、列宽、网格、变量单元格
cargo run -p label-cli -- render samples\table-test.json --png out\table-test.png --dpi 203

# GS1 DataBar / MaxiCode
cargo run -p label-cli -- render samples\databar-maxicode-test.json --png out\databar-maxicode-test.png --dpi 203

# 富文本：<b>/<i>/<u> 内联样式
cargo run -p label-cli -- render samples\rich-text-test.json --png out\rich-text-test.png --dpi 203

# IPL（Intermec Direct Graphics）/ DPL（Datamax）
cargo run -p label-cli -- render samples\product-label.json --ipl out\product-label.ipl --dpi 203
cargo run -p label-cli -- render samples\product-label.json --dpl out\product-label.dpl --dpi 203

# BarTender .btw：检查容器/预览、查看对象模型字符串/section/几何、提取、导入可编辑对象，或导出预览+JSON BTW
cargo run -p label-cli -- btw inspect samples\demo.btw
cargo run -p label-cli -- btw objects samples\demo.btw --json
cargo run -p label-cli -- btw objects samples\demo.btw --design
cargo run -p label-cli -- btw extract samples\demo.btw --out-dir out\btw
cargo run -p label-cli -- btw import samples\demo.btw --size 78x130 --output out\demo.json
cargo run -p label-cli -- btw import samples\demo.btw --objects --output out\demo-objects.json
cargo run -p label-cli -- btw export samples\product-label.json --output out\product-label.btw
cargo run -p label-cli -- btw export samples\btw-native-simple.json --output out\btw-native-simple.btw --native
cargo run -p label-cli -- btw export samples\btw-native-multi.json --output out\btw-native-multi.btw --native

# BarTender BTXML：多个 <Command>/<Print>，PrintSetup 份数与序列，NamedSubString 变量
cargo run -p label-cli -- btxml samples\btxml-test.xml --dry-run --out-dir out\btxml --protocol zpl

# 原生设计器/查看器
cargo run -p label-ui -- samples\product-label.json

# CSV / Excel 逐行批量输出 PNG（列名对应 {变量名}；--sheet 可选索引或名称）
cargo run -p label-cli -- render samples\rotation-variable-test.json --csv samples\products.csv --out-dir out\batch
cargo run -p label-cli -- render samples\rotation-variable-test.json --xlsx samples\multisheet.xlsx --sheet Second --out-dir out\batch
cargo run -p label-cli -- render samples\rotation-variable-test.json --sqlite labels.db `
  --query "SELECT MODEL, SN FROM labels WHERE SN >= 200 ORDER BY SN DESC" --out-dir out\batch
# ODBC（示例用 Access Text Driver 读 CSV）
cargo run -p label-cli -- render samples\rotation-variable-test.json `
  --odbc "Driver={Microsoft Access Text Driver (*.txt, *.csv)};Dbq=F:\AI Work\LabelForge\out\watch-in;Extensions=csv;" `
  --query 'SELECT * FROM "products.csv"' --out-dir out\odbc-batch

# 先看队列；TSPL 会自动优先 Xprinter/TSC/Zebra 标签机
cargo run -p label-cli -- printers

# 发给 Windows 打印机队列（TSPL RAW，--copies 可多份）
cargo run -p label-cli -- print samples\product-label.json --printer "Xprinter XP-D10" --copies 1
cargo run -p label-cli -- print samples\product-label.json --printer "TSC TE200"

# 通过 Windows 驱动打印（任意 Windows 打印机，自定义纸张尺寸）
cargo run -p label-cli -- print samples\product-label.json --printer "TSC TE200" --driver

# 发给网络打印机
cargo run -p label-cli -- print samples\product-label.json --host 192.168.1.50 --port 9100

# 变量覆盖与表达式调试
cargo run -p label-cli -- render samples\expressions-test.json `
  --png out\expressions-set.png --set NAME=zheng --set CODE=42
cargo run -p label-cli -- expr "日期 {DATE:yyyy-MM-dd} 偏移 {DATE+1w:yyyy-MM-dd} 计数 {COUNTER:100:5}" --row 3

# ZPL（Zebra）：原生文本/条码/QR/形状，CJK/旋转/复杂元素自动回退 ^GFA；打印时 Zebra 队列自动选 ZPL
cargo run -p label-cli -- render samples\product-label.json --zpl out\product-label.zpl --dpi 203

# 母版页：与标签同尺寸，元素先绘制、变量合并
cargo run -p label-cli -- render samples\rotation-variable-test.json --master out\master-test.json --png out\master-render.png

# 变数据批量打印：CSV/Excel/SQLite 每行一个作业；--dry-run 只写文件不发给打印机
cargo run -p label-cli -- print samples\expressions-test.json --csv samples\products.csv `
  --dry-run --out-dir out\jobs --serial-start 500 --protocol zpl --copies 2
cargo run -p label-cli -- print samples\expressions-test.json --xlsx samples\multisheet.xlsx `
  --sheet Second --dry-run --out-dir out\jobs --protocol zpl

# 本地 HTTP/JSON 渲染 API（默认 127.0.0.1:7780）
cargo run -p label-cli -- serve --port 7780 --root data --template samples\rotation-variable-test.json `
  --token viewer:view123 --token operator:op123 --token admin:adm123
# 请求带 Authorization: Bearer op123（或在 JSON/form 中传 "token":"op123"）
# 角色：viewer 只读；operator 可 /render /render-form；admin 可 GET /audit
# HTTPS：--tls-cert cert.pem --tls-key key.pem（PEM，Rustls）
# 浏览器打开 http://127.0.0.1:7780/ 使用 Web Print 表单（模板下拉来自 data\library）
# POST /render {"template":"KCD-102N 产品标签","values":{"MODEL":"API-TEST"},"format":"png"} -> image/png
# GET /templates -> 标签库列表；GET /health -> {"status":"ok","version":"0.1.0","templates":N}
# 每次 POST 写入 data\audit.jsonl；admin 可 GET /audit，或 label store --root data audit

# RFID：GTIN-14 → SGTIN-96 EPC
cargo run -p label-cli -- epc 80614141123458 --company-prefix 0614141 --serial 12345 --filter 3
# ZPL / TSPL 写 EPC 到 RFID 标签（单张）
cargo run -p label-cli -- render samples\rotation-variable-test.json --zpl out\rfid.zpl `
  --rfid 3074257BF7194E4000003039
cargo run -p label-cli -- render samples\rotation-variable-test.json --tspl out\rfid.tspl `
  --rfid 3074257BF7194E4000003039

# 文件监视（Commander 雏形）：新 CSV/XLSX/XML 自动按行渲染 PNG
cargo run -p label-cli -- watch --dir incoming --template samples\expressions-test.json --out-dir out\watch
# 触发 TSPL/ZPL/EPL/CPCL/IPL/DPL 作业（--dry-run 写文件，去掉则发 --printer）
cargo run -p label-cli -- watch --dir incoming --template samples\expressions-test.json `
  --out-dir out\watch-jobs --dry-run --protocol zpl --copies 2

# XML 数据源：属性或子元素都会变成变量
cargo run -p label-cli -- render samples\rotation-variable-test.json --xml samples\products.xml --out-dir out\xml-batch
cargo run -p label-cli -- print samples\rotation-variable-test.json --xml samples\products.xml --dry-run --out-dir out\jobs --protocol epl

# EPL2 / CPCL 原生作业
cargo run -p label-cli -- render samples\product-label.json --epl out\product-label.epl --cpcl out\product-label.cpcl --dpi 203

# 打印队列
cargo run -p label-cli -- queue --printer "Xprinter XP-D10"
cargo run -p label-cli -- cancel 12 --printer "Xprinter XP-D10"
# 重打历史中的最新作业（1 = 最新）；--dry-run 只写作业文件
cargo run -p label-cli -- reprint 1 --dry-run --out-dir out\reprint

# UDI 合规校验
cargo run -p label-cli -- udi "0101234567890128112601011726123110LOT42"

# 标签库、版本与打印历史
cargo run -p label-cli -- store --root data save samples\product-label.json
cargo run -p label-cli -- store --root data list
cargo run -p label-cli -- store --root data versions sample-kcd-102n
cargo run -p label-cli -- store --root data history
cargo run -p label-cli -- store --root data audit

# System Database：用户/角色/token（token 仅显示一次）
cargo run -p label-cli --bin label-admin -- --root data add-user alice --role admin
cargo run -p label-cli --bin label-admin -- --root data users
cargo run -p label-cli --bin label-admin -- --root data disable-user alice
# `label serve --root data` 会自动加载 data\system.db 中的活动用户
```

## 变量与表达式

文本、条码、QR 和图片路径中的 `{...}` 在渲染时解析：

| 语法 | 结果 |
|---|---|
| `{MODEL}` | 变量值；大小写不敏感回退 |
| `{MODEL\|upper}`、`{MODEL\|left:3}` | 大小写/裁剪转换；`right:N`、`mid:start:len` 同 |
| `{CODE\|mod10}`、`{CODE\|mod43}` | 追加 GS1 / Code 39 校验位 |
| `{DATE:yyyy-MM-dd}` | 当前日期；`HH:mm:ss`、`fff`、`tt` 等 token |
| `{DATE+1w:yyyy-MM-dd}` | 日期偏移 `d/w/m/y`，支持 `+`/`-` |
| `{TIME:HH:mm:ss}` | 当前时间 |
| `{COUNTER}`、`{COUNTER:100:5}` | 批量行计数器（起始/步长） |

未知占位符保留原样，便于在设计器中发现漏配变量。文档变量是默认值，
CSV/Excel/SQLite 行值或 `--set` 会覆盖同名变量。整批渲染共用同一时钟快照。

## 目录

```text
crates/
  label-core       文档模型、单位、序列化
  label-barcode    条码/QR 编码
  label-render     tiny-skia/cosmic-text 渲染、PDF、TSPL/ZPL/EPL/CPCL/IPL/DPL
  label-btw        BarTender .btw 容器、预览、对象模型与 native 模板导出
  label-print      Windows RAW spooler + GDI + TCP 9100
  label-store      文件标签库、版本快照、打印历史
  label-ui         eframe/egui 原生壳
  label-cli        命令行
samples/           样例标签 JSON
docs/              功能矩阵、架构与实施计划
```

## 目标与边界

“1:1”指功能、交互和打印输出对齐，不是复制 BarTender 的代码、资源或驱动。完整功能矩阵见
`docs/BARTENDER_FEATURE_MATRIX.md`。

架构说明见 `docs/ARCHITECTURE.md`；UI 交接计划见 `docs/UI_PLAN.md`。
