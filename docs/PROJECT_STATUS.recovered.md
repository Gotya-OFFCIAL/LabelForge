<!--
  恢复说明（非原文，2026-12-12 由断电前收尾 worker 生成）：
  本文件是从 omp 会话记录重建的 PROJECT_STATUS.md，来源 sessionId 01a267ed-4043-71c8-8a1c-8113a0d401ad
  会话文件 C:\Users\zheng\.omp\agent\sessions\--C--Windows-System32--\2026-12-12T01-45-31-459Z_01a267ed-4043-71c8-8a1c-8113a0d401ad.jsonl
  重建方式：解析该 jsonl 中 22 条与 PROJECT_STATUS 相关的工具调用/结果（read 全文 + sed/rg 行号片段），按行号拼装。
  正文全部来自日志原文，未改写；无法重建处以 HTML 注释标注 [RECOVERED-GAP-A]。
  片段与行号映射表：F:/Agent/Cache/minimaxcode/tmp_recover/frag/manifest.tsv
-->
# LabelForge 项目状态

更新：2026-12-11 12:50

## 目标

纯 Rust 编写，按功能矩阵 1:1 对齐 BarTender。不是 Tauri/WebView，也不是 Python 包装；UI、渲染、条码、打印全部 Rust。

## 位置

- 工程：`F:\AI Work\LabelForge`
- 文档：`docs/BARTENDER_FEATURE_MATRIX.md`、`docs/ARCHITECTURE.md`、`docs/UI_PLAN.md`
- 样例：`samples/product-label.json`（78×130 mm 产品标签）、`samples/rotation-variable-test.json`、`samples/datamatrix-test.json`、`samples/table-test.json`、`samples/databar-maxicode-test.json`
- 输出：`out/`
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
- `render --zpl out.zpl` 生成 ZPL 位图作业；`print --protocol tspl|zpl`，Zebra 队列自动选 ZPL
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
- 原生文件对话框（rfd）：Open / Save As / Export PNG/PDF/ZPL；Ctrl+O、Ctrl+Shift+S
- 打印队列：`label queue` 列出发送中作业、`label cancel <id>` 取消（Windows EnumJobsW/SetJobW）
- 自动保存：编辑后每 2 秒写 `out/autosave.json`
- File → Export ZPL；Zebra 打印机自动发送 ZPL

#### 渲染/打印
- `render_zpl`：`^XA/^PW/^LL/^GFA/^PQ/^XZ` 1-bit 光栅作业
- 批量 PNG 使用 `Renderer::render_context`，每批共用同一时钟快照，`{COUNTER}` 按行递增
- ZPL 位图作业已验证生成；实机 Zebra 出纸待测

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

- `.btw` 导入/导出（公开资料：barmaid 解析文件头 + 2 PNG + zlib 容器，完整对象模型需样本）
- GS1 复合码/条码 HRI 细化（MaxiCode、GS1 DataBar、UDI 校验已完成）
- TSPL RFID 写入、ISO 15693（SGTIN-96 编码 + ZPL `^RFW,H` 已支持）
- ODBC 写入/参数化、SQL Server 实例联调（读取已支持 ODBC 连接串）
- ZPL 原生指令（当前为 `^GFA` 位图）；IPL/DPL（EPL2/CPCL 已完成）
- Windows 打印驱动实机校准、队列实时状态（逐字节重打已完成）
- UI：产品库多表/图片分类、组件模板库、批处理对话框
- System Database/权限/角色/审计策略（Web Print 模板库与审计日志已完成）
- System Database 用户/策略（API 角色、HTTPS、审计日志已完成）

<!--
  重建清单（2026-12-12）：
  - 已恢复：基线 = 会话开始时（01:46:44）read 工具结果中的完整 188 行文档，正文 100% 取自该原文。
  - 已按最终版覆盖：第 11-14 行「位置」段；### 原生打印协议；表格对象 3 条；队列 1 条；### 服务/安全 4 条；
    ### 组件库 2 条；## 验证状态（2026-12-12）19 条（角色/TLS/TSPL RFID/组件 4 条取自日志最后一条 205-216 行片段）；
    ## 关键缺口 8 条（2026-12-12 版）+ System Database 用户/策略 1 条。
  - 缺失区间 1：最终版约第 117-159 行（2026-12-12 增量小节，含中间态出现过的标题行 ### UI 视觉）正文未出现在日志中。
  - 缺失区间 2：首部「更新：」时间戳仍是会话开始时的写法，日志里没有更新后的版本。
  - 缺失区间 3：## 验证状态（2026-12-11）整段使用会话开始时的版本，会话后期的逐条微调未完全反映。
  - 待补：System DB 验证项见 docs/PROJECT_STATUS.systemdb-verification.fragment.md。
-->