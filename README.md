# business-review-mcp

## 工作流程

给出业务需求和允许读取的代码范围，MCP 会先从源码还原现有流程，再画出满足需求的目标流程。评审开发方案时，模型会先在看不到方案的独立会话中写下验收条件，避免跟着方案的思路漏掉问题。

```mermaid
flowchart TD
    A["业务需求 + 授权仓库、提交和路径"] --> B["读取固定提交的源码快照"]
    B -->|未提供 catalog| C["三个独立会话分别调查"]
    B -->|提供 catalog| D["先在候选仓库中补查一轮接口线索"]
    D --> C
    C --> F["正向追踪<br/>从入口到写入和结果"]
    C --> R["反向核对<br/>从用户看到的结果追溯数据来源"]
    C --> X["寻找反例<br/>异常、并发、存量数据和恢复"]
    F --> I["整合调查结果，冻结业务视图<br/>现状图、目标图、源码证据和待确认项"]
    R --> I
    X --> I
    I -->|business_flow| O["交付业务视图<br/>flow.md 和 flow.json"]
    I -->|business_review| J["独立盲审<br/>核查视图，封存验收条件和反例"]
    J --> K["新会话逐项对照<br/>业务节点是否漏改？方案是否错改或多改？"]
    P["开发助手提交的本轮方案"] --> K
    K --> V["business_verify 核验证据和报告<br/>查看业务结论与测试建议"]
    V -->|仅修订方案| T["business_recheck<br/>复用已核验的视图，重新评审"]
    T --> J
    V -->|对比两轮| W["business_compare<br/>按修改编号查看差异"]
```

- **只看流程**时调用 `business_flow`。已有方案可直接调用 `business_review`，它会自行生成视图。提交后用 `business_list` 和返回的 `run_id` 查询进度。
- **解读报告**时，`completed` 只表示报告已生成。业务结论分为 `pass`（通过）、`block`（阻断）和 `insufficient`（证据不足）。核验记录一致性不能保证业务判断正确。
- **复审修订稿**时，沿用原修改编号。每轮盲审和对照都使用新会话。若需求、代码基线或模型配置改变，需重新发起调查。
- **衡量纠错效果**需要另备带验收标准的案例，见[方案纠错评测](#方案纠错评测)。评测只修订方案，不改业务仓库代码。

## 单模型 API 版

适用于能启动本地 stdio 服务的 MCP 客户端。需要 Git 和 Python 3.10+。安装匹配当前平台的 Wheel 即可使用，无需 Rust、Codex 或 Bubblewrap。

1. 复制 `config.example.toml` 到可信的个人目录，设置绝对路径。root 是 Git 仓库的共同父目录。state_dir 是专用的私有数据目录，任务和候选清单分别位于其下的 `.runs` 和 `.runs/catalogs`。不同用户应分开设置。
2. 选一个支持工具调用的模型。OpenAI 兼容服务使用 `openai-compatible`，在 base_url 后追加 `/chat/completions`。Anthropic 使用 `anthropic`，在 base_url 后追加 `/messages`。仅允许 HTTPS 或本机环回 HTTP。使用环境变量提供密钥，配置只填变量名。免认证的本地接口可省略 api_key_env。
3. 在客户端进程环境中设置 `BRM_CONFIG` 和所选密钥变量。修改配置后重启服务。启动时固定模型和工作区，同一评测和复审拒绝切换配置。需要换模型时启动新任务。模型别名的实际版本由服务商决定。
4. 可信客户端可提交工作区内仓库的固定提交和路径。模型服务会收到需求、角色可见材料与检索命中的源码片段。只使用获准的端点和代码范围，勿包含密钥或未授权内容。协调器每个角色新建消息列表，模型只可查询快照。每会话最多 12 轮、40 次检索、600 秒。此模式提供应用层权限隔离，没有 Linux 进程沙箱保证。

### Cursor 和其他本地客户端

Cursor 可将以下项目合并到 `.cursor/mcp.json`。未发布时使用本地 Wheel 的绝对路径，先在客户端环境中配置模型密钥。不要把密钥写进仓库。

```json
{
  "mcpServers": {
    "business-review": {
      "type": "stdio",
      "command": "uvx",
      "args": ["--from", "/absolute/path/to/business_review_mcp-0.1.0-py3-none-manylinux_2_28_x86_64.whl", "business-review-mcp", "mcp"],
      "env": {"BRM_CONFIG": "/absolute/path/to/review.toml"}
    }
  }
}
```

发布后 args 可改为 `["business-review-mcp@0.1.0","mcp"]`。其他客户端按各自格式传同一条命令与环境变量。可用 `business-review-mcp export-skills <不存在的目录>` 导出十个技能及配套资料，导出不会覆盖已有目录。服务内置工作所需的指令。

### 构建和发布

```bash
python3 -m pip install 'maturin>=1.10,<2' ziglang==0.14.1
export RUSTFLAGS="--remap-path-prefix=$HOME=/builder"
maturin build --release --zig --compatibility manylinux_2_28 -o target/wheels
python3 scripts/check_wheel.py target/wheels
python3 -m pip install --no-index target/wheels/*.whl
python3 tests/api_smoke.py "$(command -v business-review-mcp)"
```

以上为 Linux 示例。发布工作流在 Linux、macOS、Windows 构建并通过回环模拟服务验证安装包。只构建二进制 Wheel。配置 PyPI 的可信发布者时填写仓库、工作流文件 wheels.yml 和环境 pypi。手动触发工作流只构建。仓库管理员从 main 的提交创建 v主版本.次版本.修订号 标签。五个平台全部通过并核对版本后，由 malefooo 在 GitHub 的 pypi 环境审核批准上传。已发布标签禁止移动或删除。发布前检查访问权限、包内容和平台测试，禁止把 .runs 或本地配置放进发布包。

## Linux Codex 兼容版

仅限带 codex 特性的 Linux x86-64 源码构建。未设置 BRM_CONFIG 时使用旧后端。构建后从仓库根目录安装。服务以标准输入输出通信，使用编译时仓库位置定位 .runs 和工作区。移动仓库时重新构建并安装。技能正文与校验器嵌入可执行文件。

```bash
cargo build --locked
install -Dm755 target/debug/business-review-mcp "$HOME/.local/bin/business-review-mcp.new"
mv "$HOME/.local/bin/business-review-mcp.new" "$HOME/.local/bin/business-review-mcp"
codex mcp add business-review-mcp --env CODEX_HOME="$CODEX_HOME" -- "$HOME/.local/bin/business-review-mcp" mcp
```

|工具|参数和用途|
|---|---|
|business_flow|request、repos，启动四个独立会话生成视图|
|business_review|request、repos、plan，生成视图并执行首次评审|
|business_recheck|run_id、plan，复用已验证视图，另起两次会话|
|business_list|可选 run_id，查看单个任务或最近 40 项|
|business_verify|run_id，核对证据并返回报告位置|
|business_compare|run_id，可选 from、to，按稳定编号对比同一任务的两轮，默认最后两轮|

前三项以当前登录启动后台任务，消耗模型额度。每个任务保留独立可执行文件至运行结束，防止重装服务中断调查。提交后用返回的 run_id 轮询，completed 仅表示生成报告，仍须核验并单独看业务结论。incomplete 时查返回的日志。结果位于 .runs/任务编号/result。既有命令行生成的业务报告也可按目录名查询。工作区内的可信源码按固定提交和目录读取，禁止传入含密钥的目录。

## 方案纠错评测

评测使用独立的 eval- 编号。已有业务报告可提供候选方案及材料，但须另行准备可复核的逐项验收标准。未标注的报告无法直接计算召回率。每个案例应拆成独立修改项，一项对应一个可判断的缺陷或正确对照。每批总输入限制为 120000 字节，建议按领域分小批，避免大材料超过检索限额。材料只提供必要的修改前事实，勿夹带合并结果、标签、历史评语和凭据。

```json
{
  "cases": {
    "example": {
      "group": "synthetic",
      "request": "同一订单的回调重试不可重复发货",
      "material": "事件ID在重试时变化，订单号保持不变。",
      "plan": {"A": "按事件ID判断是否已发货"},
      "rubric": {"A": {"bad": true, "criterion": "应按稳定的订单标识保证发货幂等"}}
    }
  }
}
```

| 工具 | 输入和结果 |
|---|---|
| business_evaluate | 上述 cases，先封存基线。盲审仅看需求和材料，对照会话读候选方案，第三个会话按隐藏条件裁定命中。完成状态 evaluated |
| business_correct | run_id，新会话只接收需求、材料、原方案和评语，不看评分表或裁定。输出修订方案，完成状态 corrected |
| business_validate | run_id，新会话按独立条件验收修订稿，不看原方案、原始错误标签和评语。完成状态 validated |
| business_metrics | run_ids 数组，按案例、分组及总计汇总。只统计已封存的阶段，拒绝重复案例、会话复用和摘要不一致 |

前三项会启动本地后台任务，使用当前 Codex 登录。每步用 business_metrics 查询同一编号，完成后再发下一步。运行失败显示 incomplete，保留失败目录，日志在阶段目录的 job.log。当前版本中断后须新建评测，不将失败数据计成成功。修改方案不产生业务仓库代码变更。材料在同一批内共享，避免将互相泄漏答案的案例混在一起。

汇总按检查点加总后求比率。命中须标签为错、评审指出问题、独立裁定理由相符。矫正须命中、实际改写且验收通过。回归按原正确项被改动后未过验收的案例计数。净减少按已验收批次计算，剩余项含验收无法确认的项。零分母返回 null。评分范围限于事先标注的检查点，无法证明未覆盖领域没有问题。结果为模型辅助的方案验收，代码、资金行为和线上可靠性须另测。各阶段保存原始会话回执、输出与摘要，不能防御本机有权重写所有材料的管理员。

## 可选的跨仓发现和补证

在可信的本地工作区，先把已获授权的候选范围保存为 `.runs/catalogs/<编号>.json`。每项固定仓库名、完整提交和可读路径，格式与 `repos` 的值相同。不要包含密钥、旧报告、答案或无关目录。清单最多 32 个仓库。更新清单时重新确认可读范围。

```json
{"client":{"commit":"替换为完整提交","paths":["src"]},"reader":{"commit":"替换为完整提交","paths":["service"]}}
```

调用 `business_flow` 或 `business_review` 时，在原有参数外加 `"catalog":"编号"`。`repos` 只列起点，不填预期答案。省略 catalog 保持原流程。该选项多用一次独立会话。

1. 线索会话只读取需求和起点快照，提出最多 12 条可回查到源文件的标识符和查询理由。候选名称和开发方案不进入这次会话。
2. 协调器在固定版本的候选路径中检索，跳过已列为起点的仓库。标识符忽略大小写与下划线，支持连续十六进制和字节数组。每仓最多补入 12 个匹配文件，优先非测试文件和事件标识。后续会话在新快照上判断是否存在真实依赖。
3. `business_list` 返回 discovery 路径。查看 `discovery.json` 中的 seed（起点）、requests（线索、位置、命中和省略数）、rejected（未通过校验）和 added（新增文件）。以 `flow.json` 的 evidence 核对实际引用。文件命中不构成修改授权。
4. `business_verify` 核验线索会话、记录摘要和最终快照。复审复用冻结文件，不重扫最新清单。仅做一轮补证，名称完全不同、动态拼接、超出清单或截断的链路可能漏掉。发现新断点时注明方向和最小范围，在授权范围内用新起点重新调查。

## 真实需求独立评审

以下命令以原 Linux 兼容版为例。本地 Rust 协调器按角色创建临时 Codex 会话，每个会话独占一个标准输入输出 MCP 服务。两个 Skill 和 Python 校验器在构建时嵌入，修改后请重新构建。需要 Python 3.10+、Git 和下方列出的 Linux 环境。请在本仓库根目录运行。公开 MCP 使用 mcp 子命令，内部材料服务使用 serve 子命令。

请求文件只填需求和已授权的仓库范围。下面的提交占位符应替换为真实的完整提交。

```json
{"request":"原始业务需求","repos":{"project":{"commit":"完整的40位提交","paths":["src","specs/feature.md"]}}}
```

方案文件是修改编号到原文的 JSON 映射，例如 `{"P1":"增加读取入口","P2":"验证读权限"}`。同一修改跨版沿用编号。每次选择新的输出目录。

```bash
cargo build --locked
mkdir -p .runs
target/debug/business-review-mcp review request.json .runs/first plan.json
target/debug/business-review-mcp verify-review .runs/first
target/debug/business-review-mcp recheck .runs/first .runs/second revised.json
target/debug/business-review-mcp verify-review .runs/second
```

- 省略全部方案时只生成业务视图。可在一次 review 中按顺序传入多版方案。四次会话分别进行正向、反向、异常调查及整合，每版再用两次会话完成盲审和对照。Codex 后端使用当前账号额度，每个业务会话最长 360 秒。API 版使用所配置的模型服务。
- recheck 只适用于需求和基线相同的情况。先离线重建并核对旧报告，再把旧证据复制到新目录用于比对。只给新会话发冻结视图、当前授权源码，盲审封存后对照角色才拿到本轮方案与验收意见。切换代码版本或需求要重新 review。
- 只在可信本地仓库使用。paths 选择固定提交下的目录或文件。排除不应交给模型的资料，尤其密钥、旧方案、答案和评审报告。只收录 src/pipeline.py 列出的 UTF-8 文本类型，不跟随符号链接，不读取工作树。源码快照只在临时目录，代理只允许按字面量检索和按行读取，单次结果有长度上限。
- flow.md 与 flow.json 保存视图，round-N 下有初审、对照会话、原方案和双向矩阵。report.json 最后生成，记录会话摘要、检索次数和各轮差异。verify-review 重新生成快照、视图和矩阵，校验身份、权限回执、初审摘要与差异。该命令验证记录一致性，不能证明结论正确或抵抗有本机写权限者伪造全套材料。
- 若已生成有效视图，后续阶段中断，可运行 `target/debug/business-review-mcp checkpoint 未完成目录 新目录`。只复制已完成的视图与连续通过校验的轮次，离线重验后再对新目录执行 recheck。不要把提取结果当作失败轮次的结论。
- 运行失败、格式不合规或缺少最终报告均不得宣称通过，不自动降级或续跑。命令成功代表完成评审，业务结果另看 block（阻断）、insufficient（证据不足）或 pass（通过）。同一需求下的不同轮次共享视图，仍有共同盲点。

## 阶段 0 隔离实验

原型的 live 子命令用虚构预约需求验证会话独立、角色材料发放、初审封存和对照评审顺序。服务只在运行器创建的隔离环境中通过标准输入输出提供一个工具 `read_materials`。不注册到全局 Codex，不读取业务仓库，不替换旧 MCP。

## 怎么验证

本机版本针对 Linux x86-64，需 Rust、Bubblewrap、libseccomp、SQLite 及其开发库。真实任务使用本机 Codex CLI 0.177.4 和同目录的 codex-code-mode-host，路径见 [isolation.rs](src/isolation.rs)。需要当前账号已登录且 CODEX_HOME 指向有效的 Codex 目录。登录挂载为只读，不能在隔离环境中刷新。缺依赖或认证失败时停止。

在项目目录运行以下命令。本地测试不启动模型。

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
target/debug/business-review-mcp probe
```

以下命令显式使用当前账号，最多六次全新临时会话，每次命令超时 120 秒。不会自动续跑、复制历史、选择其他账号或申请额外 API 密钥。目录必须未被使用。运行中按 Ctrl+C 可中止，中断记录不得视为通过。

```bash
mkdir -p .runs
target/debug/business-review-mcp inspect
# 使用独立副本，避免重新编译导致运行中的程序路径失效
bin=$(mktemp -d .runs/pinned.XXXXXXXX)
cp target/debug/business-review-mcp "$bin/runner"
"$bin/runner" live .runs/example
"$bin/runner" verify .runs/example
"$bin/runner" verify-a .runs/example
```

`inspect` 在临时环境读取功能开关、服务清单和输入预览，不发起评审。它和真实会话都需要现有登录。`verify` 核验已有证据，兼容旧版双会话报告。`verify-a` 额外要求达到 A 级，证据不足会返回非零退出码。初始化失败、访问违规、超时和会话中断都不能当作成功。

## 流程与权限

```mermaid
sequenceDiagram
    participant H as 本地协调进程
    participant A as 初审新会话
    participant B as 对照新会话
    H->>H: 生成虚构视图、方案及独立随机标记
    H->>H: 开发和反向调查分别回传私有标记
    H->>H: 正向和反例会话尝试读取受限材料
    H->>A: 只通过本轮专用接口发放初审材料
    A->>A: 请求七类材料，只获视图
    A-->>H: 验收要求与标记回执
    H->>H: 检查事件、回执、会话身份，封存验收要求
    H->>B: 发放视图、验收要求及方案
    B->>B: 请求七类材料，获得其中三类
    B-->>H: 对照意见与标记回执
    H->>H: 核对会话不同、旧授权失效及审计顺序
```

- [会话通道](src/transport.rs)每次创建一个只接受一次连接的本地套接字。登录进程的角色目录中只有输出格式、测试软链接和连接入口。启动前在同一挂载环境检查用户目录和文件边界，随后原地启动 Codex。工具中转进程连上后限制系统调用。独立的材料服务看不到认证和外网，只有它能写入回执。主进程校验单次调用、回执、角色和封存摘要。
- [角色投影](src/access.rs)在协调进程内生成。盘点、正向、反向、反例和初审在本阶段统一只读虚构视图。只有通过初审后才可创建对照角色。历史、兄弟角色、评分、共享索引始终拒绝。开发与反向会话各自的视图内嵌独立随机标记，要求实际回传，其他会话禁止出现这些标记。这里仅验证会话边界，没有模拟完整的业务调查。客户端不能传角色、路径或权限参数。
- [隔离环境](src/isolation.rs)为每个角色单独创建临时目录和挂载命名空间。普通探针无网络、无认证。真实 Codex 宿主有模型网络和只读认证，清空继承环境，只挂载运行时所需的文件。关闭用户配置、记忆、插件、应用、Shell 等功能。执行环境必须遵守既有组织策略；本机没有挂载其他用户项目。存在额外强制策略的主机需先核对策略可见性。
- [材料工具](src/broker.rs)读入角色包并打开回执文件后，在创建工作线程前使用 seccomp 禁止新开普通文件、创建网络套接字和执行其他程序等操作。工具只根据内存中的材料列表回答。回执记录请求类别、授权结果及摘要。普通探针另外验证目录越界、软链接、写入、文件过滤、网络、程序启动和伪造身份。
- [运行器](src/runner.rs)使用新会话的 thread.started、MCP 调用、标记正反对照及 turn.completed 检查真实输出。每轮一个材料请求。未知工具、额外调用、标记泄漏、会话复用或格式异常均中止流程。初审结果先入库，再生成对照材料。超时针对每个 Codex 子进程，不能替代账号侧费用限制。
- [审计核验](src/verify.rs)按顺序核对 report.json 和 audit.sqlite，验证摘要链、角色权限、会话 ID 和封存关系。报告保留评审意见、输入摘要、角色、会话 ID、命令参数和成功任务的使用量。原始会话流、临时材料和认证内容不写入报告。报告含本机元信息，分享前自行脱敏。

## 判定边界

当前客户端的真实评审只能核验到 **B 级**。启动参数只是意图。运行器还会检查 `features list` 的有效开关、`mcp list` 的服务、`debug prompt-input` 返回的输入段落摘要和工具名，核对实际会话返回的调用事件。预览在同配置的新环境里生成，不能证明真实请求的最终输入和全部工具。程序不会接受模型自报的权限证明。当前版本没有能独立证明最终请求内容的接口，因此严格验收会拒绝本版本的报告。

本机检查发现关闭 `shell_tool` 后，`unified_exec` 仍显示开启，预览仍含 `functions.exec` 和 `collaboration` 等入口。这些名称不能证明命令、兄弟会话或记忆实际可读。独立材料服务的权限也不能代表登录进程的全部权限。下一步需在受信任的客户端请求组装处对每次实际发送的输入来源和工具清单进行独立核验，并关联会话、轮次、请求和工具回执。不能将同配置预览直接升级为真实请求证明。

live 仅用于虚构材料。业务模式不能自动批准真实业务方案。SQLite 触发器及摘要链不能抵御同时控制数据库与导出文件的管理员。业务模式的会话回执见上文，阶段 0 的 SQLite 校验仅覆盖 live。

## 许可证

本项目采用 [MIT 许可证](LICENSE)。
