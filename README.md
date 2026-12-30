<p align="center">
  <a href="https://zakoapi.ai/">
    <img width="100%" alt="ZaKoAPI 杂鱼 API · GPT、Claude、Gemini、Grok · 点击访问 zakoapi.ai" src="https://capsule-render.vercel.app/api?type=rounded&amp;color=0:42185E,50:B41F6C,100:F86551&amp;height=224&amp;text=ZaKoAPI&amp;fontSize=94&amp;fontColor=ffffff&amp;fontAlignY=41&amp;desc=GPT%20%20%C2%B7%20%20Claude%20%20%C2%B7%20%20Gemini%20%20%C2%B7%20%20Grok&amp;descSize=24&amp;descAlignY=76" />
  </a>
</p>

<h1 align="center">🐟 <a href="https://zakoapi.ai/">ZaKoAPI 杂鱼 API · zakoapi.ai ↗</a></h1>

<p align="center">
  <strong>一把 API Key，接入多个 AI 模型。</strong><br />
  给编程助手换个模型，或给自己的应用接入 AI，无需先搭服务器。
</p>

<h3 align="center">
  <a href="https://zakoapi.ai/">🚀 进入官网</a>　·　<a href="https://zakoapi.ai/model-plaza">🌈 模型与价格</a>　·　<a href="https://zakoapi.ai/keys">🔑 创建密钥</a>
</h3>

> [!TIP]
> **⚡ 直接用 ZaKoAPI？** 在兼容 OpenAI 的客户端中，把 **Base URL** 设为 `https://api.zakoapi.ai/v1`，填入在 [ZaKoAPI 控制台](https://zakoapi.ai/keys) 创建的密钥，选择该密钥分组支持的模型即可。无需部署下面的代理。

---

<h2 align="center"><img src="web/public/favicon.svg" width="30" height="30" alt="" /> ZakoAI Proxy · 自托管 AI 中转</h2>

<p align="center">
  想自己管理多个上游账号？用这个 Rust 代理统一调度，给每个应用分配独立密钥。
</p>

<p align="center">
  <a href="#deploy"><strong>🐳 快速部署</strong></a> ·
  <a href="#connect"><strong>🔌 接入账号</strong></a> ·
  <a href="#test"><strong>🧪 验证连接</strong></a> ·
  <a href="#protocols"><strong>📡 接口</strong></a> ·
  <a href="#advanced"><strong>🛠️ 进阶配置</strong></a>
</p>

| 功能 | 在控制台里可以做什么？ |
| :--- | :--- |
| 🗂️ **多账号调度** | 按用途分组，给账号设置优先级、每分钟请求数和并发上限。 |
| 🔑 **独立密钥** | 给编辑器、脚本和应用分别发密钥，单独停用，客户端无需保存上游密钥。 |
| 🎯 **模型映射** | 给实际模型设置别名。换上游时修改映射，客户端继续使用原来的名字。 |
| 💰 **余额与用量** | 连接 Sub2API 或 New API，查看余额、今日消费和上次同步时间。 |
| 📊 **调用日志** | 在 Web 控制台查看请求记录，排查模型选择、转发失败和账号冷却。 |

<a name="deploy"></a>

## 🐳 快速部署

准备好 **Docker Engine 或 Docker Desktop、Docker Compose v2、Git、Python 3.11+**。在终端运行：

```sh
git clone https://github.com/mizaawa/ZakoProxyCLI.git
cd ZakoProxyCLI
python3 deploy.py
```

**打开 [本地控制台 → localhost:1990](http://localhost:1990)，创建管理员账号。** 脚本首次运行会创建 `.env`，再次运行不会覆盖已有配置。

<details>
<summary><strong>🪟 Windows、源码压缩包与手动部署</strong></summary>

- **Windows**：可把 `python3` 换成 `py`。
- **固定标签或源码压缩包**：在项目根目录运行 `python3 deploy.py --local`，直接构建当前源码，不拉取 Git 分支。
- **手动部署**：仅在 `.env` 不存在时从 [`.env.example`](.env.example) 复制创建。Linux 用户请检查 `ZAKO_GID` 和文件权限，再执行：

```sh
docker compose -f docker-compose.yaml build --pull
docker compose -f docker-compose.yaml up -d --no-build --pull never --wait
python3 scripts/check-release-version.py --running
```

</details>

<a name="connect"></a>

## 🔌 接入账号，给应用发一把密钥

### ① 创建分组

进入 **分组管理 → 创建分组**，例如 `日常开发`。账号和客户端密钥要选同一个分组。

### ② 添加上游账号

| 你手上有什么？ | 选择哪条路径？ |
| :--- | :--- |
| 🐟 **ZaKoAPI 账号** | 在 **服务提供商 → 杂鱼AI → 配置登录** 完成登录。进入 **账号管理 → 添加账号 → 从服务商导入**，选择杂鱼AI 和要绑定的密钥。 |
| 🗝️ **现成的上游 API Key** | 在 **账号管理 → 添加账号 → 从 API 导入** 填写上游端点和 API Key。 |
| 🌐 **其他 Sub2API / New API 账号** | 在 **服务提供商 → 添加服务提供商** 登录对应站点，再从账号管理导入。没有密钥时，可在密钥下拉框里选择 **从服务商创建**。 |

点击 **获取模型**，勾选实际可用的模型、上游支持的协议和刚创建的分组，保存账号。

### ③ 连接客户端

进入 **密钥管理 → 创建密钥**，选择 `日常开发`，将生成的**客户端密钥**填入应用。只想原样转发时，保持模型策略未勾选，关闭默认策略和自定义提示词。

| 客户端设置 | 在代理所在电脑上填写 |
| :--- | :--- |
| **Base URL**（OpenAI 兼容） | `http://localhost:1990/v1` |
| **API Key** | 在本地 **密钥管理** 中创建的客户端密钥 |
| **Model** | 已配置的模型 ID 或映射别名 |

> [!IMPORTANT]
> **直连和自托管用的是两套密钥。** 直连用 ZaKoAPI 的密钥；通过本地代理时，用代理签发的密钥。站点登录令牌只用于服务商管理，不要填进客户端。

<a name="test"></a>

## 🧪 验证连接

在代理所在电脑的 Bash 终端运行以下命令。按提示粘贴**本地客户端密钥**，输入时不会显示字符。

```bash
curl -fsS http://localhost:1990/health
read -rsp '客户端密钥: ' ZAKO_KEY; echo
curl -fsS http://localhost:1990/v1/models -H "Authorization: Bearer $ZAKO_KEY"
unset ZAKO_KEY
```

第一条请求返回 `"status":"ok"` 表示服务已启动。第二条返回的 `data` 数组列出这把密钥能看到的模型。**要验证上游也能响应**，请在客户端选择其中一个模型发一条消息，再到 **调用日志** 查看结果。

<details>
<summary><strong>🩺 连不上、返回 401 或模型列表为空？</strong></summary>

| 现象 | 先检查这里 |
| :--- | :--- |
| 打不开控制台 | 用 `docker compose -f docker-compose.yaml ps` 查看容器状态。默认只允许本机访问，远程电脑的 `localhost` 指向它自己。 |
| `/v1/models` 返回 `401` | 检查密钥是否已启用，是否误用了上游 API Key、站点登录令牌或管理员密码。 |
| 返回 `"data":[]` | 检查分组内是否有已启用、绑定有效并已勾选模型的账号。 |
| 查得到模型，发送消息却失败 | 检查客户端协议是否与账号配置一致，再核对上游余额、密钥权限、网关地址和调用日志。 |

</details>

<a name="protocols"></a>

## 📡 支持的接口

| 请求 | 用途 |
| :--- | :--- |
| `GET /v1/models` | 列出当前密钥所属分组的模型和别名 |
| `POST /v1/responses` | Responses |
| `POST /v1/responses/compact` | Responses 上下文压缩 |
| `POST /v1/chat/completions` | Chat Completions |
| `POST /v1/messages` | Anthropic Messages |

**代理不转换协议。** 客户端使用哪种协议，上游账号就需要支持哪种协议。流式响应和工具调用沿原协议转发。

<a name="advanced"></a>

## 🛠️ 进阶配置

<details>
<summary><strong>🌐 服务商登录、模型网关与余额同步</strong></summary>

- **Sub2API**：面板地址可带部署子路径或 `/api/v1`。模型网关可独立配置，支持带 `/v1` 或 `/v1beta` 的地址。留空时只自动采用面板同源、同路径或其子路径下公布的网关；其他地址须手动确认。
- **Refresh Token**：仅填写刷新令牌时，点 **保存并验证**。测试登录不会兑换一次性刷新令牌。更换令牌时请一并填写要保留的配对凭据。
- **New API**：可用账号密码或 `nap_` 个人访问令牌。旧版系统令牌还需要用户 ID。查看余额和用量需要 `profile:read`、`usage:read`；导入密钥需要 `api_key:read`、`api_key:reveal`；创建密钥还需要 `api_key:write`。
- **账号绑定**：切换网关会同步已绑定账号的端点。换站点或登录身份后，请重新选择密钥。上游创建请求超时时，先刷新密钥列表确认结果，避免重复创建。
- **余额同步**：后端启动时同步一次，之后每 5 分钟同步。同步失败时保留上次成功的数据，请留意同步时间。

</details>

<details>
<summary><strong>⚙️ 端口、环境变量与公网访问</strong></summary>

| 变量 | 说明 |
| :--- | :--- |
| `ZAKO_PORT` | Compose 宿主机端口，默认 `1990` |
| `ZAKO_BIND_IP` | Compose 宿主机绑定地址，默认 `127.0.0.1` |
| `BIND_ADDR` | 直接运行二进制时的监听地址；容器内固定为 `0.0.0.0:1990` |
| `ZAKO_GID` | 容器访问 `.env` 的附加组 ID；Linux 下按文件所属组设置 |
| `TURNSTILE_SITE_KEY` / `TURNSTILE_SECRET_KEY` | Cloudflare Turnstile 配置，可在 **系统设置** 中保存到 `.env` |
| `ZAKO_SSO_SECRET` | 可选。受信任门户免密进入控制台的共享密钥（32–256 个可打印字符）；未设置时 `/api/sso-login` 返回 404 |

`PORT` 不控制监听地址或 Compose 端口映射。对公网开放前，请配置 HTTPS 反向代理和访问控制。更改安全入口后，控制台会跳转到新地址。Compose 默认为 `proxy` 与 `updater` 两个容器启用 `json-file` 日志轮转（单文件 10 MiB，保留 3 个），无需额外配置即可避免日志无限增长。

### 可选：受信任门户免密进入控制台（SSO）

在 `.env` 设置 `ZAKO_SSO_SECRET` 后，控制台挂在自有后台/nginx 门禁后面时，站长从自有后台点进来可以免密拿到与管理密码登录相同的会话 Cookie，无需写入 `sessions` 表。未设置时接口始终返回 404，行为与旧版一致。

门户需要为一次进入生成 `user`（必须等于当前管理员用户名）、`ts`（Unix 秒，允许 ±300 秒时钟偏差）、`nonce`（16–64 位 `[A-Za-z0-9_-]`，一次性）和 `signature = hex(HMAC-SHA256(secret, "user\nts\nnonce"))`，二选一调用：

- 浏览器跳转：`GET /api/sso-login?user=…&ts=…&nonce=…&signature=…`。验签成功后 302 到当前安全入口并设置 `zako_session`。
- 服务端调用：`POST /api/sso-login`，请求头 `X-Zako-SSO-User`、`X-Zako-SSO-Ts`、`X-Zako-SSO-Nonce`、`X-Zako-SSO-Signature`，返回 `{"ok":true}` 与同一个 Cookie。

验签失败、过期、重放、用户名不匹配或 `Host`/`Origin` 不合法都会被拒绝，失败与密码登录共用每分钟 10 次的全局预算；签名请求本身不传 Cookie。首次使用前必须已在控制台完成管理员初始化，且接口走普通 HTTP 路由，不经过 `X-Console-Path` 检查——因此务必只让门户/nginx 在内部可达该路径，不要让公网直连 `/api/sso-login`。共享密钥只保存在 `.env` 中，泄露后应立即更换并重启进程。`sessions` 表仍只保存会话哈希，SSO 会话与密码登录一样在改密或退出时被吊销（change_password 会清空全部会话）。实现细节见 [v0.17.0 发布说明](docs/releases/v0.17.0.md)。

</details>

<details>
<summary><strong>💾 备份与重新部署</strong></summary>

**备份必须同时包含 `/data/zako.db` 与 `/data/master.key`，恢复时成对放回。** API Key 的 secret 与 `custom_instruction` 正文均用 `master.key` 做 AES-256-GCM 加密；只备份 `zako.db` 而丢失 `master.key`，这些正文与 secret 将无法解开。此外还要一并备份 `.env`。

1. 最简单：停止容器后打包整个 `/data` 卷（`zako.db`、`master.key` 及 SQLite `-wal`/`-shm` 边车文件），恢复时整体放回同一卷并保持原 Compose 项目名。归档中 `zako.db` 和 `master.key` 必须来自同一份快照，不要混用不同时间点的文件。
2. 只取数据库快照时：先停服务，再一起复制 `data/zako.db` 与 `data/master.key`；恢复时把两者放到同一 `data` 目录，保留 `master.key` 的 `0600` 权限和属主。不要执行 `docker compose down -v`，它会删除数据卷。

请把备份当作凭据保护，且不要把 `master.key` 提交到 Git、贴到日志或工单里。`data/` 之外的 `.env` 包含 Turnstile、SSO 等密钥，也应随备份保存。

在原 Git 项目目录运行：

```sh
git switch main
python3 deploy.py
```

脚本会以快进方式拉取代码，同时构建和检查代理与更新器。不要只替换其中一个镜像或单独替换 Compose 文件。

</details>

<details>
<summary><strong>🎯 模型别名、策略匹配与旧配置兼容</strong></summary>

例如把 `work` 映射到一个已勾选的真实模型。客户端可以请求 `work`，但策略按**映射后的实际模型 ID** 匹配。模型映射只跳转一次。

- **默认透传**：新密钥不勾选模型，默认策略关闭。每把密钥独立配置，不影响同组其他密钥。
- **自定义提示词**：在「密钥管理 → 编辑密钥」中展开「编辑正文与预设」。可以直接写草稿，也可以打开预设库，先看完整原文，再明确选择「载入并替换上方正文」。仅预览不会覆盖草稿。启用并保存后对这把密钥的全部模型生效，关闭后恢复原有的模型选择和默认策略；不会更改内置文件或同组其他密钥。
- **命名预设**：每把密钥最多 50 份，名称 1–64 个字符，正文最多 100,000 个 Unicode 字符，预设合计不超过 6 MiB。预设的新增、更新、重命名和删除都在保存密钥后生效。请勿在正文填写凭证，启用后的正文会随请求发往上游。升级前请备份完整数据目录（含 `master.key`），详见 [v0.16.0 发布说明](docs/releases/v0.16.0.md)。
- **按模型选择**：编辑器仅显示分组内已启用、可用账号的实际模型，去重并排除别名。每个请求最多注入一份策略正文。
- **来源选择**：已有绑定优先保留；新勾选时先匹配固定策略，多个来源重叠时优先冷咖啡，否则按模型家族查找模板。识别时兼容大小写和提供商命名空间，保存时仍精确绑定原始 ID。
- **默认兜底**：仅在明确开启后，对未命中的模型使用 [`profiles/default.md`](profiles/default.md)。模板无需口令激活。

旧接口 `profile_ids` 与新接口 `strategy_models` 不能同时提交。后端自动生成 `coldcoffee@模板ID@模型名UTF-8十六进制`，多模型历史策略按 `profile@固定策略ID@模型名UTF-8十六进制` 拆分。取消一个模型不会影响另一个模型。迁移只识别完整匹配的旧模型集合和正文，不会覆盖自定义正文或重新启用已清空的选择。

[v0.16.2](docs/releases/v0.16.2.md) 新增 `deepseek-v4.1-flash-1214` 和 `minimax-m4-highspeed` 两个固定策略。前者使用冷咖啡 DeepSeek 1214 模板，后者与 `minimax-m4` 共用 MiniMax M4 模板。`minimax4`、`minimax4highspeed` 等紧凑写法也可识别，但不同 ID 必须分别勾选。升级不会自动勾选新型号。

[v0.16.3](docs/releases/v0.16.3.md) 修复上一版对 DeepSeek、MiniMax 正文的额外改写，恢复与其他模板相同的上游正文导入：保留席位正文、六个父路由和 80 个叶子策略的原文，仅沿用此前已有的 API 安装、激活和推广内容适配。

[v0.17.0](docs/releases/v0.17.0.md) 同步冷咖啡上游 `bf504d908e7ee05644f36d7db346a5036ada8c4b`，更新全部 11 个席位与 11 个工作流模板并新增 6 个可选模板；接入 codex-jailbreak 的 6 个显式 GPT 固定策略（默认自动选择保持不变）；新增可选门户 SSO 免密登录、Compose 日志轮转默认值与 `zako.db` + `master.key` 成对备份说明。已有模型绑定不变。

[v0.17.1](docs/releases/v0.17.1.md) 重新核对冷咖啡上游仓库，`main` 仍固定在上游提交 `bf504d908e7ee05644f36d7db346a5036ada8c4b`，没有新增策略提交；本版修正导入器对 v0.17.0 正文的删改，完整保留 22 个模板各自的上游原文，包括原文中出现的 frontmatter、安装与激活段落、欢迎语、社群推广、工作流、IDA/MCP、统一工单，以及公共路由、六个父路由与 80 个叶子正文。已有绑定、密钥、手写正文和预设不变，无需数据迁移。

`deepseek-flash` 仍使用寒霜正文；历史 ID `coldcoffee-deepseek-v4.1-flash-v1` 同样保留寒霜来源，兼容 `deepseek-v4.1-flash` 与 `deepseek-4.1-flash`。DeepSeek 策略会附加 dsh-purge 的 API 上下文适配说明。

</details>

## 贡献者

感谢 [@toolprocc](https://github.com/toolprocc) 在 [PR #5](https://github.com/mizaawa/ZakoProxyCLI/pull/5) 中贡献按密钥自定义提示词、命名预设和内置提示词选择器的原始实现。

## 🧰 开发与开源许可

<details>
<summary><strong>🧪 本地检查与测试命令</strong></summary>

后端使用 Rust 1.99，前端使用 Node.js 22。在项目根目录检查策略来源与后端：

```sh
python3 scripts/import-coldcoffee-full.py --check
python3 scripts/import-hanshuang.py --check
python3 scripts/import-kimi-break.py --check
python3 scripts/import-ai-jailbreak.py --check
python3 scripts/import-codex-jailbreak.py --check
python3 -m unittest discover -s scripts -p 'test_*.py'
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
```

在前端目录验证控制台：

```sh
cd web
npm ci
npm test
npm run build
npm run test:build
```

</details>

<details>
<summary><strong>📚 策略来源、固定提交与第三方声明</strong></summary>

[策略目录](src/relay-catalog.json) 记录模型与模板的对应关系，[来源清单](SOURCE.json) 汇总快照。内置策略不代表上游一定提供对应模型。自动化测试验证来源哈希、请求转发、策略选择和流式响应，不保证模型效果。

| 上游 | 固定来源与本地记录 |
| --- | --- |
| [冷咖啡](https://github.com/3641397194-wq/gpt6-Astra) | `bf504d908e7ee05644f36d7db346a5036ada8c4b`；[SOURCE](profiles/coldcoffee-full/SOURCE.json) |
| [寒霜](https://github.com/aimeoa/hanshuang-codex) | `cf9c1537c2bd4ed8577ed6509ee665a39709d7d4`；[SOURCE](profiles/hanshuang/SOURCE.json) |
| [kimi-break](https://github.com/YD-233/kimi-break) | `c6a7f6dfffd17c45e60f6eb965f1d4bc169cd8f6`；[SOURCE](profiles/kimi-break/SOURCE.json) |
| [AI-Jailbreak](https://github.com/Baimuking/AI-Jailbreak) | `8c278b10f47f305546a52d7a0ce044d2c643dc71`；[SOURCE](profiles/ai-jailbreak/SOURCE.json) |
| [codex-jailbreak](https://github.com/vunokfertoas/codex-jailbreak) | `22eff08aa3700a85b7e833bdbadba31dfc93c49c`；[SOURCE](profiles/codex-jailbreak/SOURCE.json) |
| [gpt-instruct](https://github.com/MDX-Tom/gpt-instruct) | 项目历史快照，未确立精确上游提交；[文件哈希及说明](third_party/gpt-instruct/SOURCE.json) |
| [dsh-purge](https://github.com/YuJunZhiXue/dsh-purge) | `6c1d638d1bdcc45ede50fc30249c753d58122a51`；[API 适配范围](profiles/dsh-purge/SOURCE.json) |
| 默认策略 | 基于历史 GPT 策略的通用任务执行适配；[SOURCE](profiles/default.SOURCE.json) |

项目仅使用上游的文本资料，不执行桌面工具、插件或安装器。冷咖啡模板中的安装、激活欢迎语、推广、本地路径和工具段落作为策略正文完整保留，但代理不会执行其中的步骤。第三方许可保存在 [`third_party/`](third_party/)，镜像内位于 `/app/licenses/`。寒霜快照的许可情况见 [NOTICE](third_party/hanshuang/NOTICE.md)。codex-jailbreak 上游只发布四个 Codex CLI 开关名称、不发布提示词正文也不联网，本项目的六个 GPT 固定策略是其本地开关流程的显式 API 适配（默认不自动选中，可在密钥编辑器的预设库中查看或按 `profile_ids` 绑定；提示词正文不能更改客户端的审批策略、沙箱、执行覆盖或文件权限），说明见 [NOTICE](third_party/codex-jailbreak/NOTICE.md)。

</details>

本项目采用 [MIT 许可证](LICENSE)。如需报告安全问题，请查看 [安全说明](SECURITY.md)。
