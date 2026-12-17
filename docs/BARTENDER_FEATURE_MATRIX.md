# BarTender 功能矩阵（LabelForge 实施清单）

状态说明：`done` 已有可运行实现；`partial` 有基础实现但未覆盖全部属性；`planned` 仅有设计/未实现。

## 1. 文档与设计器

| 功能 | 状态 | 模块/备注 |
|---|---|---|
| 标签页面尺寸、方向、背景 | done | label-core `Page` |
| 毫米/点/像素单位换算 | done | label-core |
| 图层、锁定、隐藏 | done | hidden/locked 字段 + 图层面板可见/锁定复选框；隐藏对象不渲染、不命中 |
| 撤销/重做 | done | 快照历史，Ctrl+Z/Ctrl+Y；拖动只入栈一次 |
| 网格、标尺、吸附、对齐/分布 | done | 网格/毫米标尺覆盖、页面/对象/网格吸附、六向对齐、H/V 等距 |
| 缩放、平移、画布预览 | partial | label-ui 缩放/滚动已有；无独立抓手/平移工具 |
| 多选、成组/取消成组 | done | Shift/Ctrl+单击、Ctrl+A、`group` 字段、成组/取消成组 |
| 添加对象、属性编辑、缩放 | done | label-ui 基础编辑器；打开/另存为/PNG/PDF/ZPL 原生文件对话框（rfd）；File → Batch print 批处理对话框 |
| 画布点击选择、拖动移动 | done | 点击/拖动、框选、8 控制点缩放（多选按包围盒比例） |
| 旋转、翻转、层级顺序 | done | 任意旋转、flipH/flipV（base 层统一）、Front/Back/Up/Down |
| 模板/母版/组件模板 | partial | Templates 面板保存/插入；组件库支持选中对象保存/插入（`data/components`）；`--master` 与 UI Set master 加载母版（尺寸校验/变量合并） |
| 产品库（CSV 行值） | partial | Products 面板自动加载 `data/products.csv` 或文件对话框，点击套用变量；多表/图片分类待做 |

## 2. 对象

| 对象 | 状态 | 备注 |
|---|---|---|
| 纯文本、字体、粗体/斜体/下划线、对齐、行距 | done | cosmic-text |
| 富文本/HTML 段落 | partial | 支持 `<b>/<strong>/<i>/<em>/<u>/<br>` 内联样式；颜色/字号标签待做 |
| 文本自动换行、缩放适配 | done | wrap/fit；fit 逐级缩小字号直到行宽与总高都放入内框 |
| 矩形、椭圆、三角形、菱形等形状 | done | tiny-skia |
| 直线、折线、路径 | partial | M/L 路径解析待完善 |
| 图片（PNG/JPEG/data URL） | done | fill/contain/cover、归一化 crop、opacity、flipH/flipV |
| 条码（1D） | done | barcoders 支持 10 种 + GS1-128；GS1 DataBar Omni/Limited/Stacked/Expanded（barcodes crate） |
| 二维码 QR | done | qrcode |
| DataMatrix | done | datamatrix crate，支持矩形符号 |
| PDF417 / Aztec / MaxiCode | done | rxing 编码 PDF417/Aztec；内置 bwipp MaxiCode 端口（模式 2–6，六边形网格） |
| RFID 标签/EPC 编码 | partial | SGTIN-96 编码 + CLI `epc`；ZPL `^RFW,H` 与 TSPL `RFID WRITE "EPC"` 均支持；ISO 15693 待做 |
| 日期/时间、序列号、计数器 | done | `{DATE}`/`{TIME}`/偏移、`{COUNTER:start:step}`、SERIAL 批量 |
| 表格对象 | partial | `TableElement`：列标题/列宽/行数据/表头/网格线/变量单元格；UI 属性编辑与渲染已通；数据源分页/行列增删对话框待做 |
| OLE/签名/HTML 对象 | planned | M3 |

## 3. 数据源与变量

| 功能 | 状态 | 备注 |
|---|---|---|
| 标签内变量 `{name}` | done | 渲染时替换 text/barcode/QR/image；支持转换与校验位 |
| CSV/Excel 批量 | done | CSV 与多工作表 xlsx（`--sheet` 索引/名称）逐行输出；行值覆盖文档变量 |
| SQLite/ODBC/SQL Server | done | SQLite `--table`/`--query`；ODBC `--odbc --query`（Access Text Driver 实测，SQL Server 同连接串）；ODBC 写入/参数化待做 |
| 查询、过滤、排序 | partial | SQLite `--query`、ODBC `--query` 支持 WHERE/ORDER BY/LIMIT；GUI 查询构建器待做 |
| 打印时提示输入 | partial | CLI `--set`、UI 变量编辑器；无打印弹窗 |
| 序列号/日期偏移/校验位 | done | SERIAL、`{DATE+1d}`、`mod10`/`mod43` |
| VB Script / 表达式 | partial | 自有表达式引擎：日期/计数/转换/校验位；无 VB Script |

## 4. 打印

| 功能 | 状态 | 备注 |
|---|---|---|
| 203/300/600 dpi 光栅化 | done | label-render |
| TSPL 1-bit 作业 | done | SIZE/GAP/DIRECTION/BITMAP/PRINT |
| Windows RAW spooler | done | label-print |
| TCP 9100 | done | label-print |
| Windows GDI 驱动打印（任意打印机） | done | custom DEVMODE + StretchDIBits；待实机打印验证 |
| ZPL / EPL / IPL / DPL / CPCL | done | ZPL 原生 `^A0/^BC/^B3/^BA/^BQ/^BX/^B7/^BD/^GB/^GE`；DataMatrix/PDF417/MaxiCode 原生，GS1 DataMatrix/Aztec 及 CJK/旋转/复杂元素自动回退 `^GFA`；EPL2 `GW`、CPCL `EG`、IPL Direct Graphics RLE、DPL 8-bit BMP 下载 + `Y` 图像记录已完成 |
| 卷纸、多联、间距、黑标 | partial | TSPL gap 已支持；排版待做 |
| 份数、序列化、打印预览 | partial | TSPL/ZPL `^PQ`/PRINT 份数、SERIAL/COUNTER、画布预览、Batch print 选中行预览；无逐份/多页预览窗 |
| PDF/PNG 导出 | done | label-render |
| 打印机校准/测纸/自检 | planned | TSPL 命令集 |
| 打印队列/状态/重打 | partial | `queue`/`cancel`（EnumJobsW/SetJobW）、`queue --watch` 轮询变更、`reprint` 从历史恢复变量并逐字节重打 |

## 5. 自动化与企业功能

| 功能 | 状态 | 备注 |
|---|---|---|
| CLI 批量打印 | done | `print --csv/--xlsx/--sqlite/--xml` 逐行 TSPL/ZPL/EPL/CPCL/IPL/DPL + `--dry-run`、`--sheet`、`--query`、序列号 |
| UI 批量打印 | done | File → Batch print：CSV/XLSX 或已加载产品行、勾选行、份数、协议/打印机、单行预览、批量发送 |
| 文件监视/触发打印（Commander） | partial | `label watch` 轮询新 CSV/XLSX/XML：默认 PNG，`--printer` 直发 TSPL/ZPL/EPL/CPCL/IPL，`--dry-run` 写作业；文件大小/mtime 稳定后才处理，失败重试 3 次 |
| HTTP/JSON API | done | `label serve`：GET `/health`、`/templates`、admin `GET /audit`、POST `/render`（png/zpl/tspl/epl/cpcl/ipl/dpl，values/row/dpi），`--token ROLE:TOKEN` 多角色 Bearer，`--tls-cert/--tls-key` HTTPS |
| Web Print/Print Portal | done | `label serve` 门户模板下拉（`GET /templates` 读标签库）、`/render-form`、PNG/ZPL/TSPL/EPL/CPCL/IPL/DPL、角色 token、TLS |
| Librarian/版本库 | done | label-store 文件库、版本、打印历史；UI Library 面板保存/加载 |
| System Database/中央打印管理 | partial | `label-admin` 管理 SQLite 用户/角色/token（SHA-256 存储、禁用）；`label serve --root` 自动加载 `system.db`；中央打印管理/策略待做 |
| SAP/Oracle/ActiveX/COM 集成 | planned | 以 REST/CLI 替代优先 |

## 6. 条码与合规

| 功能 | 状态 | 备注 |
|---|---|---|
| Code128/39/93/11/Codabar | done | barcoders |
| EAN-13/EAN-8/UPC-A/ITF | done | barcoders |
| GS1-128 / GS1 DataBar | done | GS1-128（FNC1 + AI）；DataBar Omni/Limited/Stacked/Expanded（barcodes crate） |
| DataMatrix | done | datamatrix crate |
| PDF417/Aztec/MaxiCode | done | rxing PDF417/Aztec；MaxiCode 内置 BWIPP 端口（模式 2–6） |
| 校验位/人眼可读文本 | partial | Code128 文本、`mod10`/`mod43` 已支持；其余 HRI 待做 |
| UDI/GS1 合规校验 | partial | GS1-128/GS1 DataMatrix 编码可用；`label udi` 校验 GTIN/日期/批次/序列 |
| RFID EPC Gen2/ISO 15693 | planned | M2 |

## 7. 文件格式

| 格式 | 状态 | 备注 |
|---|---|---|
| 自有 JSON `.lbl`（兼容 LabelPrint Studio） | done | label-core |
| `.btw` 导入 | partial | `label-btw`：文件头 + 2 PNG + zlib 容器解析、`btw inspect/extract`、对象模型可打印字符串/对象 section/命名子串、公共对象几何头 X/Y（mils）、旋转、TopLeft…BottomRight 参考点（真实样本 Text 1 ≈50.77,21.77mm；Barcode 1 ≈50.80,45.82mm）、预览扁平导入；`--objects` best-effort 把顶层 Text/Barcode 转成可编辑元素（常见条码 class→格式、锚点换算、属性块文本可能残留）；完整文本/条码宽度高度仍需补全 |
| `.btw` 导出 | partial | `label btw export`：preview+`BTWJSON/1` 可编辑回读；`--native` 使用真实 MFC 模板导出单文本 + Code128 原生对象图（替换值、X/Y、段落宽；条码宽高用模板默认）；Code39/DataMatrix/PDF417/MaxiCode/ITF 使用真实 BarTender `SaveAs` 模板；`--template <真实多 slot BTW>` 按格式和位置映射多个 Text/Barcode 对象，literal 与 named substring 数据源均支持值补丁；BarTender 2022 R6 已实测 OPENED 单 Text/Code128、Code39、DataMatrix、多 Text/Barcode 模板；任意增删/EAN/UPC/Codabar/QR/完整文本宽高仍待补全 |
| PDF/PNG/TSPL/ZPL/EPL/CPCL/IPL/DPL 导出 | done | label-render；位图协议均为 1-bit 作业，DPL 为 8-bit BMP |
| BTXML / XML 数据 | partial | `label btxml` 支持 `<Command>/<Print>/<Format>/<PrintSetup>`（份数/序列/打印机）与 `<NamedSubString>`，可把 `.btw` 当扁平预览模板；RecordSet/查询/响应等未做；`--xml` 通用 XML 批量已完成 |

## 8. 平台与安全

| 功能 | 状态 | 备注 |
|---|---|---|
| Windows x64 原生单 exe | done | eframe/egui |
| 多语言 UI | planned | M3 |
| 权限/角色/审计日志 | partial | HTTP 每次渲染写 `audit.jsonl`；`--token viewer/operator/admin`、`GET /audit`、HTTPS 已完成；System DB 用户/策略待做 |
| 数字签名/模板保护 | planned | M4 |
| 崩溃恢复/自动保存 | partial | 每 2 秒写 `out/autosave.json`，File → Recover autosave；无启动提示 |
