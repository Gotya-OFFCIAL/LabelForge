# LabelForge 架构

## 核心原则

1. **毫米单位**：文档模型和所有元素坐标都用 `f64` 毫米；只在光栅化时按 `dpi` 转成设备像素。
2. **单一场景**：屏幕预览、PNG/PDF 导出、TSPL 位图、GDI 打印都调用同一个 `label-render` 场景，避免“预览和打印不一致”。
3. **1-bit 是最终目标**：打印机输出先转 1-bit，再做 TSPL 反相或 GDI DIB；颜色只用于预览和 PDF。
4. **格式与引擎分离**：`.lbl` JSON 只是文档格式之一；`.btw` 导入器、数据库数据源都只把数据填进 `Document`，渲染器不关心来源。

## 数据流

```text
.lbl JSON / .btw importer / CSV / Excel / SQLite / ODBC / XML
                    |
                    v
              label-core::Document
        (page, layers, elements, variables)
                    |
        expr::ResolveContext
        ({DATE}/{TIME}/{COUNTER}, transforms)
                    |
          +---------+----------+
          |                    |
          v                    v
  label-render            label-print
  tiny-skia/cosmic-text   Windows RAW / GDI / TCP 9100
          |
          +--> RGBA PNG
          +--> PDF (raster image)
          +--> MonoImage (1bpp)
                    |
              +-----+------+------+------+------+------+
              v            v      v      v      v      v
        TSPL BITMAP  ZPL NATIVE  EPL2 GW  CPCL EG  IPL DG  DPL BMP
```

## Crate 边界

| crate | 职责 | 不应依赖 |
|---|---|---|
| `label-core` | 文档模型、单位、序列化、变量定义、表达式解析 | 渲染、打印、UI |
| `label-barcode` | 1D/2D 编码为 bit/模块矩阵 | 渲染、UI |
| `label-render` | 场景光栅化、PDF/TSPL/ZPL/EPL/CPCL/IPL/DPL 生成 | 打印传输、UI |
| `label-btw` | BarTender `.btw` 容器、预览 PNG、zlib 容器读取、对象字符串/section、公共几何头（X/Y/旋转/参考点）、preview+JSON 导出、内置单 Text+Code128 原生 MFC 模板导出、`--template` 多 Text/Code128 slot 映射 | 渲染、打印、UI |
| `label-print` | Windows RAW/GDI/TCP 传输 | UI |
| `label-store` | 文件标签库、版本快照、打印历史 | 渲染、UI |
| `label-ui` | egui 编辑器、多选/成组/对齐/图层/网格 | 打印细节（通过 label-print 调用） |
| `label-cli` | 批处理、渲染、打印、表达式调试 | UI |

## 渲染约定

- `dpi` 可以是 96（屏幕）、203/300/600（打印机）。
- 文本：`size` 是 pt；`font_size_px = size * dpi / 72`。
- 1D 条码：先编码成 bit 序列，再按元素宽度均分模块；不拉伸已有位图。
- QR/DataMatrix：按模块矩阵绘制，保留 quiet zone；不缩放图片。
- 旋转/翻转：元素先画到全页透明层，再以元素中心合成旋转与 `flipH`/`flipV` 缩放；后续可优化为局部层。
- 变量：`{name}` 在 text/barcode/QR/image 的值上替换；`expr::ResolveContext` 同时提供 `{DATE}`/`{TIME}`/`{COUNTER}`、转换与校验位。文档变量是默认值，批量行值覆盖同名变量；一批共用一个时钟快照。

## 打印路径

- **TSPL RAW**：`label-render::render_tspl` 生成 `SIZE/GAP/DIRECTION/REFERENCE/SPEED/DENSITY/SET TEAR/CLS/BITMAP/PRINT`，由 `label-print::send_raw` 作为 `RAW` 数据类型送 Windows spooler，或 `send_tcp` 送 9100。
- **ZPL RAW**：`label-render::render_zpl` 优先输出原生 ZPL 记录（`^A0` 文本、`^BC/^B3/^BA/^BQ` 条码/QR、`^GB/^GE` 形状），CJK、旋转、富文本、图片/表格等无法无损映射的元素自动用整页 `^GFA` 覆盖层回退；头 `^XA/^CI28/^PW/^LL/^LH`，尾 `^PQ/^XZ`。Zebra 队列自动选用，也可 `--protocol zpl` 强制。`--rfid <hex>` 加入 `^RFW,H^FD<hex>^FS` 写 EPC。
- **EPL2 RAW**：`render_epl` 生成 `N/Q/q/S/D/GW/P` 作业；`GW` 原始位图按 EPL2 约定 1=白、0=黑，因此复用 TSPL 的取反行数据。
- **CPCL RAW**：`render_cpcl` 生成 `! 0 200 200 <height> <copies>/PAGE-WIDTH/EG/FORM/PRINT`；`EG` 使用十六进制位图，1=黑，与 ZPL `^GFA` 同极性。
- **IPL RAW**：`render_ipl` 生成 Direct Graphics 列 RLE 作业，末端按份数重复 `p`。
- **DPL RAW**：`render_dpl` 先把整页编码为 8-bit BMP（2 色调色板、bottom-up），用 `<STX>IDb<name>` 下载到模块 D，再用 `1Y...` 图像记录和 `Q/E` 打印；无需打印机本机字体或条码命令。
- **Windows GDI**：`label-print::print_gdi` 用 `DocumentPropertiesW` 设置自定义纸张（DEVMODE 偏移 72..84），`CreateDCW`/`StartDocW`/`StretchDIBits` 输出 1-bit DIB；适合任意有 Windows 驱动的打印机。
- **队列**：`label-print::list_jobs`/`cancel_job` 直接调用 `EnumJobsW`/`SetJobW`（`JOB_INFO_1W`），CLI 暴露 `queue`/`cancel`。
- **重打**：`PrintRecord` 保存源路径、协议和变量值快照；`label reprint <index>` 按历史恢复文档变量后重新生成作业，`--dry-run` 可输出待发送字节。
- **PDF**：`label-render::render_pdf` 以指定 dpi 光栅化后嵌入 PDF，页面尺寸按毫米设置。

## 文件监视（Commander 雏形）

`label watch --dir <dir> --template <json> --out-dir <dir>` 每秒轮询目录：

- 发现新的 `.csv` / `.xlsx` / `.xml` 后按行渲染 PNG 到 `<out-dir>/<stem>/0001.png...`
- `--printer` 直接发送 TSPL/ZPL/EPL/CPCL 作业；`--dry-run --protocol ...` 写作业文件便于核对
- `--once` 处理现有文件后退出，适合测试/批处理；常驻模式先等待文件大小/mtime 稳定一轮，失败最多重试 3 次

## HTTP/JSON API

`label serve` 用 `std::net::TcpListener` 启一个本地 HTTP 服务，每连接一个线程：

- `GET /health` → `{"status":"ok","version":"...","templates":N}`
- `GET /templates` → 标签库列表 `{name, uid, path, modified}`
- `GET /` → 本地 Web Print 表单（模板下拉）；`POST /render-form` 接收 urlencoded `template/values/dpi/row/format`
- `POST /render` → `{template, values, row, dpi, format}`；`format` 为 `png` / `zpl` / `tspl` / `epl` / `cpcl` / `ipl` / `dpl`
- `template` 可为文件路径、标签库名称或 uid；变量与 CLI 的 `--set` 同源；`{COUNTER}` 使用 `row`
- 每次 POST 写入 `<root>/audit.jsonl`，`label store audit` 可查；`--root data` 指定标签库/审计位置
- 默认绑定 127.0.0.1；`--token ROLE:TOKEN` 支持 viewer/operator/admin 多角色 Bearer（JSON/form 也可传 `token`）
- `GET /audit` 仅 admin；`--tls-cert`/`--tls-key` 启用 Rustls HTTPS；审计写 `<root>/audit.jsonl`

## 扩展点（后续 1:1 功能）

- `Element` 增加 `RichText`、`Rfid`、`Ole` 等变体（`Table` 已完成）。
- `label-barcode` 已覆盖 PDF417/Aztec/MaxiCode/GS1 DataBar；后续补 GS1 复合码。
- `label-core` 增加 `DataSource` 枚举：CSV/Excel/SQLite/ODBC/XML/HTTP（CLI 已覆盖 CSV/Excel/SQLite/ODBC/XML）。
- `label-render` 已覆盖 TSPL/ZPL/EPL2/CPCL/IPL/DPL；ZPL 2D 原生覆盖 DataMatrix/PDF417/MaxiCode，DPL 当前用整页 BMP，后续可改为原生文本/条码记录以减小作业。
- `label-ui` 增加产品库多表/图片分类（Batch print 对话框已完成：CSV/XLSX、行选择、预览、批量发送）。
- 母版页：CLI `--master` 把母版元素放在标签元素之前、合并变量并校验页面尺寸。
- `.btw` 导入/导出器：`label-btw` 已解析容器/两个预览 PNG/zlib 容器、UTF-16LE/ASCII 字符串、对象 section、命名子串和公共对象几何头（真实 Seagull 样本 360 strings/22 sections，Text 1/Barcode 1 坐标已验证）；`--native` 用真实 MFC 模板导出单 Text+Code128，`--template` 可映射多 Text/Code128 slot；任意对象增删、其他条码和完整文本/条码宽高仍待补全。
