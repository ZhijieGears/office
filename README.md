# office

- 契约：[`contract/openapi.yaml`](contract/openapi.yaml)；清单：[`gear.yaml`](gear.yaml)。
- 各语言的实现都要通过的用例：`tests/cases/<操作>.json`，一个操作一个文件（`operation`、`cases`），由 `tests/make`（Go 程序，`go run ./tests/make tests`）生成，测试重新生成并逐字节核对：每个文件都在生成器里一个部件一个部件写出来，期望的结果照写进去的内容手写，不来自任何读取程序，所以每个用例的 `source` 是 `reference`。每个用例是一批里的一项：`params` 是整批共用的参数，`gear_test.go` 的 `batch` 写明哪几个字段组成请求里的一项，`note` 说明这个用例测什么，其余字段是这一项的结果；`batch` 的字段为空时，用例的 `request` 是整个请求，其余字段是整个响应。
- 写出文件的操作（接受修订、合并、拆分、消毒、清除隐藏信息），用例里每个输出的文件写成它装的东西：`parts` 是包里排好序的部件名，`read` 是同类的读取操作读它得到的结果；测试与对比程序读回输出再比。
- 和别的实现的差分核对：`tests/sources/<参照>-<用例文件>.json` 存参照在同一批用例上的输出（头部 `reference` 写明 `name`（与 `candidates.yaml` 里的候选名一字不差）、`version`、`runtime` 与可不写的 `settings`；写出的文件存原字节，测试用本 Gear 的读取操作读回），`reference_test.go` 逐条与用例的期望值比，只略过文件里写明理由的字段（`not_expressed` 是参照给不出的，条目的 `differs` 是参照答得不同的，`skip` 是整条不比的）。导出的方法：照各参照原来的对比程序（提交 9077aa1 里的 `bench/native` 与 `bench/<参照>`）跑一遍全部用例，把每个用例的结果原样写出：
  - `python-docx-read-docx.json`：python-docx 1.2.0（`uv run --no-project --with python-docx==1.2.0`，CPython 3.15.0）。
  - `python-pptx-read-pptx.json`：python-pptx 1.0.2（同上，`--with python-pptx==1.0.2`）。
  - `openpyxl-read-xlsx.json`：openpyxl 3.1.5（同上，`--with openpyxl==3.1.5`）。
  - `calamine-read-xlsx.json`、`office_oxide-read-xlsx.json`：calamine 0.39.0、office_oxide 0.1.17（Rust 1.99.1，`cargo run --release --locked`，版本由原来的 `Cargo.lock` 钉住）。
  - `docx-revisions-accept-revisions.json`：docx-revisions 0.1.5 与 python-docx 1.2.0（uv，同上）。
  - `stetdoc-accept-revisions.json`：stetdoc 0.9.6 的库 crate stetdoc-core（Rust，同上）。
  - `docxcompose-compose-docx.json`：docxcompose 2.2.0 与 python-docx 1.2.0（uv，同上；找标记段落改为只拼 `w:t` 的文字，原来的 `itertext` 在 python-docx 1.2.0 的元素上把文字重复三遍）。
  - `vsdx-read-vsdx.json`：vsdx 0.6.1（uv，同上）。
  - `MisterDiagram-read-vsdx.json`：MisterDiagram v0.1.0-beta.9 的 misterdiagram-vsdx（Rust，按 Git 标签，同上）。
  - `mat2-remove-hidden.json`：mat2 0.15.0 的 `MSOfficeParser.remove_all`（系统的 CPython 3.14.4 带系统的 PyGObject 与 pycairo、`uv pip install --no-deps mat2==0.15.0` 加 mutagen；本机没有 Poppler 的 GObject 内省数据，导入时略去它的 PDF 解析器），写出的文件用本 Gear 的读取操作读回再比；不是 ZIP 包报 `not_package`，清理失败报 `malformed`。
  - `oletools/sanitize.json`：oletools 0.60.2 只查文件，不对同一批输入给出自己的结果，所以存它在每个有效用例的输入与本 Gear 的输出里查到的东西和那个输出的 SHA-256（`go run ./oletools <目录>` 写出文件，`oletools/check.py` 里的 `findings` 逐个查，uv 带 `oletools==0.60.2`）；`TestOletoolsFindsNothingLeftInTheSanitizedFiles` 核对现在的输出与查过的字节一致、除写明理由的以外没有查出东西，输出变了就要重新查一遍。
  - excelize 是 Go 的参照，在 CI 里直接跑：`bench/compare` 的 `TestExcelizeReadsTheLargeWorkbookAsThisGear` 让它和本 Gear 读同一个大工作簿，比同一份期望值。
- 安全输入都在用例里：DTD 与外部实体、`..` 与只差大小写的部件名、压缩炸弹（声明的大小与实际解压的字节都查）、加密的文档、二进制的旧格式、宏、外链、内嵌对象、循环的样式继承。
- Go：`github.com/ZhijieGears/office`；`office.New(数据目录, 配置)` 实现生成的 `gen.Handler`，launchpad 在进程内直接调，远程调用用 `gen.Client`，签名相同。操作的错误响应引用契约里的 `#/components/responses/Problem`，`Gear.NewError` 用 `gearkit.ProblemFor` 填它。
- 单独运行：`gear-office serve --socket PATH` 或 `--port N`，有数据时加 `--data DIR`，有模型时加 `--models DIR`，配置用 `--config FILE`；`/healthz`、`/manifest` 与 `Gear-Timeout` 头来自 [gearkit](https://github.com/ZhijieGears/gearkit)。
- 没有加载单位：每个操作只用请求里的文件，不从代码或数据建任何东西。

## 操作

| 操作 | 路径 | 做什么 |
| --- | --- | --- |
| `readDocx` | `/docx/read` | 段落、标题层级、列表、表格、图片、页眉页脚、脚注尾注、批注、修订 |
| `readXlsx` | `/xlsx/read` | 多表、合并单元格、公式值与公式文本、日期、样式、定义名；`rows` 只读一个行窗口，读完就停 |
| `readPptx` | `/pptx/read` | 幻灯片、版式、形状文字、表格、图片、备注 |
| `readVsdx` | `/vsdx/read` | 页面、形状文字与形状数据（含主控形状继承）、组合、连接 |
| `acceptRevisions` | `/docx/accept-revisions` | 接受全部修订，返回文件与条数 |
| `composeDocx` | `/docx/compose` | 把几份文档接在底稿后（分页、分节、直接接）或插到标记段落 |
| `splitDocx` | `/docx/split` | 按标题、分页符或分节拆开 |
| `sanitize` | `/sanitize` | 去掉宏、外链、内嵌对象，可选去掉超链接 |
| `removeHidden` | `/remove-hidden` | 清除元数据、修订、批注、隐藏内容、备注与个人信息（含设置部件与 ZIP 头）；要求时删敏感度标签、换随机的跟踪 ID |

文件怎样传、问题怎样报、包的限额（`file_bytes`、`unpacked_bytes`、`parts`、`ratio`，由 gear.yaml 的 `config` 的 `limits` 改）写在契约的 `info.description`；配置的范围在 gear.yaml。

功能目录分给这个 Gear 的功能：

- docx 内容与结构：段落、标题层级、表格、图片、批注、修订
- xlsx 读取：多表、合并单元格、公式值与公式文本、样式、大文件流式读
- pptx 文本、图片、备注提取
- 接受修订（清除隐藏信息在 F2）
- docx 合并、拆分、插入片段
- vsdx（Visio）读取
- Office 文档消毒：剥离宏、外链、内嵌对象
- Office 文档清除隐藏信息：元数据、修订、批注、隐藏内容

每个功能做到了哪一步、依据哪些标准与法规、五类候选找到了什么、比过哪些、选了哪个：[`candidates.yaml`](candidates.yaml)（写法见 devkit 的 README）。

## 候选与选择

每个部分都选了自己的实现并已发布：用 `archive/zip` 与一棵保留原字节的 XML 树写成，用例全过，别的候选不是用例过不全、要另起运行时或服务，就是更慢。接受修订的 stetdoc 加上包检查、以 WASM 交付后用例全过，但比自己的慢约 3.8 倍、常驻多约 66 倍（做法留在 `try/stetdoc-wasm` 分支与 `tried/stetdoc-wasm` 标签）。Rust 的 office_oxide（xlsx 读取）在它过的用例上比自己的快约 3 倍，但主要用例不过、不拦压缩炸弹，进 Go 还要 cgo 或 WASM。自己的实现跟随的上游：ECMA-376（ISO/IEC 29500）的 Office Open XML 与 Open Packaging Conventions、[MS-OFFCRYPTO]、[MS-VSDX]、[MS-OI29500] 与 [MS-PPTX]，消毒对照 oletools，清除隐藏信息对照 mat2 的删除清单；每季度看一次这些标准有没有新版、oletools 与 mat2 有没有新的发布，有变化就补用例、重新核对。内嵌图片的元数据（EXIF、XMP）停放：等 image 的元数据清除部分发布后，用 gear.yaml 的 `needs` 在进程内调用，不在这里另写。读数、每个候选没选的理由与五类找到的候选见 `candidates.yaml`。

用 devkit 的 `gearbench` 量（用法与 `bench/` 的约定见 devkit 的 README），原始输出在 `bench/results/`。`bench/cases` 写明每个部分用哪个用例文件（大文件流式读的工作表由 `bench/cases/large.go` 生成），`bench/compare/parts.go` 列出 Go 的对比程序跑的候选，每个候选的适配在 `bench/adapt/<候选>`：`Prepare` 在计时之外把用例变成它的输入，计时的只有调用本身。没通过适配的候选不计时（没有 footprint 程序），正确性测试照样报它过了几个用例；别的语言的候选都没通过适配，不计时、没有原生基准程序，量过的读数留在 `candidates.yaml` 与 `bench/results/`。自己的读数与同一进程里还有多少用例有关：archive/zip 的 flate 压缩器放在 sync.Pool 里，每次 GC 都会清空；只量少数几个部分时堆小、GC 勤，压缩器常要重新分配（只量接受修订时 flate.NewWriter 约占分配的 25%，十个部分一起量时不到 1%），所以只有在同一组部分里量的读数才能直接比。

## 版本

Go 1.27.4。

## 许可证

Apache-2.0。
