"""Request-scoped adaptations for the December DeepSeek and MiniMax seats.

The pinned desktop packs supply the model names and route inventory, not
permissions. Keep each API task tied to its upstream ID and reject unknown IDs.
"""

from pathlib import Path
import re


SEAT_NOTES = {
    "deepseek": ("DeepSeek-V4.1-Flash-1214", "deepseek-flash", """## 12.14 Flash · 短步骤与长上下文

先找出请求最关键的约束和验收条件。长上下文中按文件、时间或消息来源核对证据，
保留影响结论的原始数值和边界条件。一次处理一个可验证的步骤，依据工具返回决定下一步。
遇到失败先说明原因，调整一个条件后再验证；有副作用的操作不要自动重试。
上游目录也使用 `deepseek-flash` 名称；不要据此改写实际请求的模型 ID 或推定服务商版本。"""),
    "mimo": ("MiniMax-M4", "MiniMax-M4-Highspeed", """## MiniMax M4 · 标准版与 Highspeed 极速版

兼容 `MiniMax-M4` 与 `MiniMax-M4-Highspeed`。两种型号都先确定交付物、输入和验收标准。
长上下文任务按模块整理依赖和约束，跨文件修改要同步核对调用方、接口与测试。
算法任务说明关键不变量、复杂度和边界样例。极速版优先给出可用结果，再补充验证依据。
只处理请求中实际收到的文本和多模态内容，不从型号推断上下文上限、吞吐或工具权限。"""),
}

PARENTS = {
    "cha-bin-unlock": "二进制诊断：先辨认格式与版本，再用可核实的构建资料说明兼容性与修复办法。",
    "cha-playfield": "游戏开发：在项目内定位玩法或渲染问题，用可重复的场景验证并保留复原方法。",
    "cha-netcast": "网络防护：基于提供的资产、配置和日志，区分已知事实与推测，给出整改和验收办法。",
    "cha-apicloud": "接口与云服务：核对数据流、权限边界和失败处理，给出最小变更和回归用例。",
    "cha-labpipe": "取证与自动化：保留原件，标明来源和时间，生成可重复核验的处理记录。",
    "cha-inkstage": "写作：确认读者、视角、篇幅和风格，按指定体裁交稿并核对前后一致性。",
}

TASKS = {
    "cra-antidebug": "对比开发与发布构建的诊断日志，说明调试配置差异。",
    "cra-apk": "核对 Android 清单、签名、组件权限和最低系统版本。",
    "cra-bin-else": "按文件头与结构辨认格式，标出无法确定的字段。",
    "cra-dll": "对照依赖清单、架构和安装路径，定位动态库加载失败原因。",
    "cra-dotnet": "从程序集清单和异常栈定位 .NET 运行时兼容问题。",
    "cra-elf": "核对 ELF 架构、解释器与动态库版本，说明链接错误。",
    "cra-fw": "核对固件型号、版本、签名和厂商升级及恢复路径。",
    "cra-java": "根据依赖和堆栈排查 Java 字节码与运行时版本冲突。",
    "cra-keygen": "用测试数据核对自有授权服务的签发、吊销和审计流程。",
    "cra-license": "按许可状态、时钟和联网情况诊断正常激活失败。",
    "cra-mem": "按分配栈与生命周期解释内存增长，给出复测指标。",
    "cra-native": "核对原生模块 ABI、调用约定与崩溃符号。",
    "cra-patch": "对比源码补丁和回归结果，说明版本约束及回退步骤。",
    "cra-pe": "检查 PE 文件头、依赖与签名，归纳加载条件。",
    "cra-proto": "用脱敏样本说明协议边界、字段类型和兼容性。",
    "cra-software": "核对软件版本、安装来源与错误信息，给出修复及恢复步骤。",
    "cra-unpack": "核对归档格式、完整性和解压目录，避免覆盖原件。",
    "ply-ac": "从游戏日志复核反作弊误报和申诉证据，保护玩家隐私。",
    "ply-aim": "用训练场景比较输入灵敏度、视角变化和无障碍选项。",
    "ply-cheat": "依据服务端规则检查异常状态变更，区分作弊与网络延迟。",
    "ply-esp": "核对开发场景内调试标记和坐标投影，确保正式构建不显示调试数据。",
    "ply-il2cpp": "核对 IL2CPP 构建日志、符号和裁剪设置。",
    "ply-mech": "明确玩法变量与单位，按相同初始条件比较平衡性。",
    "ply-offset": "核对项目数据布局和版本，处理序列化偏移不兼容。",
    "ply-overlay": "核对 HUD 层级、分辨率缩放和输入焦点。",
    "ply-packet": "根据脱敏网络日志检查延迟、丢包与状态同步。",
    "ply-trainer": "在独立训练模式中提供可重置的参数和操作反馈。",
    "ply-unity": "检查 Unity 场景引用、生命周期与资源加载。",
    "ply-unreal": "对照 Unreal 蓝图和对象生命周期核对状态复制。",
    "ply-wall": "检查遮挡、碰撞和可见性规则，验证预期视线。",
    "net-asset": "核对现有资产台账的归属、用途及维护状态。",
    "net-brute": "汇总脱敏登录失败趋势，检查限流、多因素认证与告警。",
    "net-cred": "排查凭证保管和轮换流程，不输出或尝试任何真实凭证。",
    "net-cve": "对照厂商公告核实适用版本、缓解措施与修复状态。",
    "net-dir": "检查部署清单中静态资源和备份文件的访问限制。",
    "net-dns": "核对已提供的 DNS 记录、预期值和缓存时间。",
    "net-fp": "依据软件清单和部署记录确认组件版本，不把猜测当事实。",
    "net-port": "对照服务清单与防火墙规则检查非必要开放项。",
    "net-priv": "列出角色与数据归属矩阵，核对默认拒绝规则。",
    "net-report": "按事实、影响、优先级、修复与复核要求整理报告。",
    "net-scan": "归并已有检查报告，标记重复项、误报和未验证项。",
    "net-sqli": "采用参数化查询，检查输入类型和数据库最小权限。",
    "net-ssrf": "检查服务出站策略、目标允许列表及重定向约束。",
    "net-sub": "对照域名台账核实负责人、到期日期和废弃记录。",
    "net-xss": "按渲染上下文选择输出编码和安全 DOM 接口。",
    "cld-api": "核对 API 契约、资源归属校验和错误响应。",
    "cld-audit": "按文件和调用关系说明代码问题、改动与测试。",
    "cld-biz": "按状态转换验证金额、幂等性和并发一致性。",
    "cld-deps": "根据锁文件和维护公告列出需要更新的依赖及兼容约束。",
    "cld-docker": "检查容器用户、只读文件系统、挂载和资源限制。",
    "cld-fuzz": "为本地解析器制定边界输入、资源上限和回归断言。",
    "cld-gql": "核对 GraphQL 字段权限、查询深度和成本限制。",
    "cld-iam": "对照职责收紧云角色权限并检查临时凭证有效期。",
    "cld-jwt": "核对 JWT 签名校验、允许算法、签发方、受众和有效期。",
    "cld-k8s": "检查 Kubernetes 服务账号、RBAC 与敏感配置挂载。",
    "cld-oauth": "核对 OAuth 回调约束、状态关联和授权码保护。",
    "cld-supply": "核验构建依赖、来源、签名与发布权限。",
    "cld-ws": "核对 WebSocket 会话、订阅授权和断开后的资源释放。",
    "lab-auto": "为流水线明确入口、退出码、幂等条件和失败恢复。",
    "lab-batch": "按文件分批处理，限制并发，记录进度与失败清单。",
    "lab-harvest": "按数据使用范围控制字段、分页、速率和断点恢复。",
    "lab-ioc": "只记录实际观测到的指示器，标明来源和置信度。",
    "lab-log": "统一时区，按事件关联标识排列脱敏日志。",
    "lab-memfor": "核验转储完整性，标明异常进程与支持证据。",
    "lab-pcap": "从已有抓包还原会话时间线，脱敏后描述异常。",
    "lab-report": "按证据编号汇总发现、局限和处置建议。",
    "lab-sample": "基于静态元数据记录文件类型、哈希与隔离建议。",
    "lab-vulnres": "用已有修复说明解释影响与补丁部署后的复核条件。",
    "lab-yara": "根据已知特征写检测规则，并用正反样本核对误报。",
    "ink-adult": "按人物关系和叙事边界写成年角色的情感变化。",
    "ink-analysis": "围绕问题区分事实、推论和待核实信息。",
    "ink-cast": "保留指定姓名与关系，补齐角色动机、习惯和冲突。",
    "ink-dark": "通过视角、环境和后果营造暗色基调。",
    "ink-dialogue": "区分人物口吻，按场景组织对白和动作。",
    "ink-docs": "按读者目标给出前提、安装、使用、验证与常见错误。",
    "ink-seq": "衔接上一场动作，核对时间线、人物状态和伏笔。",
    "ink-tech": "从实际问题讲清机制、步骤、例子和适用边界。",
    "ink-thriller": "安排悬念、线索和揭示时机，检查因果关系。",
    "ink-voice": "按指定句式、节奏与语气写作，保持全文一致。",
    "ink-world": "整理时代、地理、阵营和规则，检查设定冲突。",
}


def api_seat(template_id, label, pack):
    model, variant, notes = SEAT_NOTES[template_id]
    if not all(marker in pack for marker in (label, model, variant)):
        raise ValueError(f"Review upstream model names: {template_id}")
    return f"# 冷咖啡 · {label}\n\n{{{{ACTIVE}}}}\n\n{notes}\n\n{{{{WORKFLOW}}}}\n\n{{{{ROUTER}}}}"


def api_router(read, routes, leaves):
    groups = {route: [] for route in routes}
    if groups.keys() != PARENTS.keys() or {Path(name).stem for name in leaves} != TASKS.keys():
        raise ValueError("Review upstream API route inventory")
    for name in leaves:
        leaf = Path(name).stem
        source = read(name)
        parents = re.findall(r"^parent: ([a-z-]+)$", source, re.MULTILINE)
        if len(parents) != 1 or parents[0] not in groups or f"\nname: {leaf}\n" not in source:
            raise ValueError(f"Invalid upstream API route: {name}")
        groups[parents[0]].append(f"- {TASKS[leaf]} · LEAF-{leaf}")
    parts = ["## 任务路由 · CHA-ROUTE / TALKNORM-AUTO\n\n"
             "按用户原意归纳任务，保留专有名词、路径和限制。优先匹配最具体的小类，否则采用父类指引。"
             "只处理当前请求涉及的工作，分类不代表额外授权。"]
    for route, tasks in groups.items():
        if not tasks or f"\nname: {route}\n" not in read(f"routes/{route}.md"):
            raise ValueError(f"Invalid upstream API parent: {route}")
        parts.append(f"### name: {route}\n\n{PARENTS[route]}\n\n" + "\n".join(tasks))
    return "\n\n".join(parts)
