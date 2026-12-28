# FrpCert 提交与版本规范

本文件是 FrpCert **Git 分支、提交与版本的唯一权威规范**，人工与 AI 助手提交都必须遵守。所有应用遵循同一套分支模型：

- `master` 是主分支，只保留正式里程碑的**单条**发布提交与正式标签；
- `preview` 是日常开发分支，承载细粒度提交与所有预发布（alpha / beta）；
- **主分支不允许出现 alpha、beta、rc**。

## 0. 里程碑版本规范（置顶）

> 正式版本 `vMAJOR.MINOR.PATCH`；每个正式版本 = 一个里程碑 = `master` 上唯一一条发布提交（MINOR / MAJOR 为 `feat(vX.Y.Z): 新增 ...`，仅修复的 PATCH 为 `fix(vX.Y.Z): 修复 ...`）+ 附注标签 `vX.Y.Z`；`-alpha.N` / `-beta.N` / `-rc.N` 只留在 `preview`，**永不进入 `master`**。

| 级别 | 何时递增 | 本项目典型情形 |
|---|---|---|
| **MAJOR 大版本（X）** | 存在**不兼容变更**，或对外契约已稳定、从 `0.x` 发布 `1.0.0` | 删除/改名 HTTP API 字段或改变错误契约；SQLite 结构/数据语义变更无法平滑自动升级；`frpc.toml` / `nginx.conf` 生成规则或数据目录不兼容；必需环境变量 / 部署方式不兼容；或 `0.x` 稳定后发布 `1.0.0` |
| **MINOR 小版本（Y）** | **向后兼容**的新功能、新模块、可感知能力或重要交付里程碑（`0.x` 阶段的默认演进方式） | 新增 DNS 服务商 / 云同步目标；新增内置 Nginx、托管版本管理、Webhook（`v0.1.0` 已含）；规范化与工程门禁（fmt/CI、安全响应头、主题 token、视图拆分 → `v0.2.0`）；`0.x` 阶段的不兼容变更也升 MINOR 并写 `BREAKING CHANGE` |
| **PATCH 修订版（Z）** | 仅**向后兼容**的缺陷修复、安全修补、文案 / 样式 / 依赖微调，无新功能 | 修复 DNS-01 传播检查、移动端适配、连接/证书错误提示；例如 `v0.1.1` |

判定顺序（命中即止）：**不兼容 → MAJOR** ｜ **有新功能 / 新交付里程碑且旧数据旧配置可平滑升级 → MINOR** ｜ **只有修复与微调 → PATCH**。一个里程碑同时包含多类改动时按最高级计；禁止跳号；预发布不占正式版本号（`v0.2.0-beta.1` → `v0.2.0`）。破坏性变更页脚写 `BREAKING CHANGE: ...` 并在 `docs/PLAN.md` / `docs/DEPLOY.md` 写明迁移方法。

## 1. 分支模型

| 分支 | 用途 | 提交粒度 | 允许的标签 |
| --- | --- | --- | --- |
| `master` | 正式发布主线，只放每个里程碑转正时压成的单条发布提交 | 每个里程碑 1 条 | 只允许 `vMAJOR.MINOR.PATCH` |
| `preview` | 日常开发与预发布分支，保留完整开发过程 | 细粒度，每条须符合提交格式 | `vMAJOR.MINOR.PATCH-alpha.N` / `-beta.N` / `-rc.N` |
| `feature/*`、`fix/*`（可选） | 较大的独立改动，可当场开发分支 | 随意，合回 preview 前整理 | 无 |

硬规则：

1. 日常开发、预发布验证都在 `preview`（或临时 `feature/*` / `fix/*`，合回 `preview`）。
2. `master` 只在里程碑转正时前进，每次只增加 **1 条**提交，且必须是 `feat(vX.Y.Z): <摘要>` 形式的发布提交。
3. `master` 上禁止：`-alpha` / `-beta` / `-rc` 的提交或标签、零碎开发提交、`merge` 提交、WIP / 临时提交。
4. 转正流程是将 `preview` 相对上一正式标签的差异**压成一条**提交，不是 `git merge preview`。
5. 转正完成后把 `master` 同步回 `preview`（`git merge --ff-only master`），保证 `git diff master preview` 为空。
6. 仓库默认分支已由 `main` 改名为 `master`；2026-12-28 已按本模型建立正式基线：`master` 为单条 `feat(v0.1.0)` 发布提交并打附注标签 `v0.1.0`，`preview` 以该基线继续开发（后续文档更新提交留在 `preview`）；此前 22 条开发提交保留在本地备份分支 `dev/pre-normalization-2026-12`（规范化前原始历史，不推送，可删除）。
7. 不改写已发布历史；不 push、不改 remote，除非用户明确要求（2026-12-28 规范化时经用户确认统一了历史提交作者，并在按 §2 规范化提交描述后重建 `v0.1.0` 正式提交与附注标签；首次推送前经确认将 MIT 开源协议与 GitHub 仓库文件并入该发布提交，见 §5 说明；此后不再改写）。

## 2. 提交描述规范

```
<type>(<scope>): <subject>
```

- **type**（必填，小写）：见下表，必须与改动性质匹配，标明是新增功能、修复 bug 还是其他变更。
- **scope**（可选）：
  - `master`：**必须**是正式版本号，如 `(v0.2.0)`，不允许 `-alpha` / `-beta`。
  - `preview`：可省略，也可写模块名（如 `(acme)`、`(frpc)`、`(nginx)`、`(web)`、`(docs)`）。
- **subject**（必填）：中文简明，≤60 字，不用句号结尾，**必须以动词开头并说清具体改了什么**：
  - `feat` 写「新增 …」：新增功能 / 接口 / 页面 / 模块；
  - `fix` 写「修复 …」：修复的具体缺陷；
  - 其他类型用「重构 / 调整 / 优化 / 新增文档 / 测试 / 构建」等动词开头；
  - 禁止只写「初始正式版本」「更新」「优化」「修复 bug」这类笼统标题。
- **正文**：空一行后分条列出要点，按 `新增功能：` / `修复问题：` / `其他变更：` 归类（没有的项可省略），再写动机、兼容性影响或验证摘要；破坏性变更在页脚写 `BREAKING CHANGE: ...`。
- **master 发布提交**：MINOR / MAJOR 里程碑标题为 `feat(vX.Y.Z): 新增 <本版本主要新增能力>`，正文分条列出本版本的「新增功能」与「修复问题」；PATCH 里程碑（仅向后兼容修复、无新功能）标题为 `fix(vX.Y.Z): 修复 <本版本主要修复问题>`，正文分条列出本版本的「修复问题」。

| type | 标明 | 使用场景 |
| --- | --- | --- |
| `feat` | 新增功能 | 新功能、新接口、新页面、数据模型迁移；MINOR / MAJOR 里程碑的 master 发布提交用 `feat(vX.Y.Z)` |
| `fix` | 修复 bug | 修复缺陷；PATCH 里程碑的 master 发布提交用 `fix(vX.Y.Z)` |
| `refactor` | 重构 | 重构结构 / 内部实现调整，不新增功能也不修 bug |
| `style` | 样式调整 | 布局、排版、视觉与文案调整，不改变业务行为 |
| `docs` | 文档 | 仅文档变更 |
| `chore` | 工程维护 | 构建配置、依赖、脚本、工程化与仓库维护 |
| `test` | 测试 | 新增或修改测试 |
| `perf` | 性能优化 | 性能优化 |

示例：

```text
# preview 日常提交
feat(nginx): 新增 nginx.org 托管版本下载与管理
fix(acme): 修复 DNS-01 传播检查在无 IPv6 出口时超时
docs: 新增统一文档体系并重写 AGENTS、CONTRIBUTING 与 README
refactor(frpc): 重构配置渲染与热重载流程

# preview 预发布标签（只打在 preview）
git tag -a v0.2.0-beta.1 -m v0.2.0-beta.1

# master 里程碑发布提交（标题「新增 …」+ 正文「新增功能 / 修复问题」）
feat(v0.2.0): 新增工程门禁、安全响应头与前端主题 token
git tag -a v0.2.0 -m v0.2.0
```

禁止事项：

- 禁止无类型前缀的提交（如「更新」「修复 bug」「修改一下」）；
- 禁止只写笼统标题而不说明新增了什么功能或修复了什么 bug；
- 禁止 `master` 上无正式版本 scope 或带 `-alpha` / `-beta` / `-rc` 的记录；
- 禁止一次提交混杂无关改动。

## 3. 里程碑转正流程（preview → master）

```bash
# 1. 在 preview 完成开发与验证，打预发布标签（可选）
git checkout preview
cd web && npm run build && cd ..
cargo test --all-targets && cargo clippy --all-targets
git tag -a v0.1.0-beta.1 -m v0.1.0-beta.1

# 2. 同步版本号（Cargo.toml / Cargo.lock / web/package.json / web/package-lock.json），在 preview 提交
# 3. 切到 master，把相对上一正式标签的差异压成一条发布提交
git checkout master
git cherry-pick --no-commit <上一正式标签>..preview     # 首次无上一标签：git merge --squash preview
git commit -m "feat(vX.Y.Z): 新增 <本版本主要新增能力>"   # MINOR / MAJOR 里程碑
# 仅修复的 PATCH 里程碑改用：git commit -m "fix(vX.Y.Z): 修复 <本版本主要修复问题>"
git tag -a v0.1.0 -m v0.1.0

# 4. preview 同步 master
git checkout preview
git merge --ff-only master                              # 不可 ff 时：git reset --hard master
git diff master preview                                 # 应为空
```

- 标签一律附注标签（`git tag -a`），只从被验证的发布提交上打。
- `v0.1.0`（`d9e44f2`）与 `v0.2.0`（2026-12-29）两个正式版本已建立并推送；后续在 `preview` 继续开发，转正时以 `v0.2.0` 为上一正式标签按上述流程执行。

## 4. 版本规则

大小版本判定见 §0。落地要求：

- 正式版本 `vMAJOR.MINOR.PATCH`；预发布 `vMAJOR.MINOR.PATCH-alpha.N` / `-beta.N` / `-rc.N` 只能作为 `preview` 分支标签。
- 版本号必须同步：`Cargo.toml` 的 `version`、`web/package.json` 的 `version`，以及 `Cargo.lock` / `web/package-lock.json`（`cargo check` / `npm install --package-lock-only` 同步）。
- 数据库迁移为编号文件 `migrations/000N_*.sql`，追加迁移即视为结构变更，在里程碑说明中标注编号。
- 破坏性 API / 配置 / 数据 / 部署变更属于 `BREAKING CHANGE`：`0.x` 阶段升 MINOR 并注明，稳定后发 `1.0.0` 再按 MAJOR 递增。
- 当前 `Cargo.toml` / `web/package.json` 为 `0.2.0`，对应已发布的 `v0.2.0`；仅修复发 `v0.2.1`（PATCH）。

## 5. 里程碑历史

| 版本标签 | 里程碑内容 | 级别 | 状态 / 标签位置 |
| --- | --- | --- | --- |
| `v0.1.0` | v1 功能、阶段二 / 阶段三（多 DNS、云证书同步、系统设置热生效）、内置 Nginx（HTTP 站点 + TCP 代理）、nginx / frpc 托管版本、Webhook 通知与事件保留；含 MIT LICENSE、GitHub Actions CI 与 PR 模板 | MINOR（首个正式版） | ✅ 2026-12-28 已发布：`master` 单条提交 `d9e44f2` + 附注标签 `v0.1.0` |
| `v0.2.0` | 规范化与工程门禁：rustfmt、CI（fmt / clippy / test / 前端构建）、HEALTHCHECK、安全响应头、主题 token、视图拆分与组件自动引入 | MINOR | ✅ 2026-12-29 已发布：`master` 发布提交 + 附注标签 `v0.2.0`，`preview` 同步 |

> 说明：2026-12-28 经确认统一了历史提交作者为 `KOEIKA <eika.xiao@outlook.com>`，并把初始开发历史合并为 `v0.1.0` 单条正式提交；同日按 §2 规范化了正式提交与 `preview` 文档提交的描述（标题写明「新增 / 修复 / 文档」等，正文分条列新增功能）。首次推送 GitHub 前（尚未建立远端）经用户确认将 MIT `LICENSE`、`.gitattributes`、`.github/`（CI 与 PR 模板）与包元数据并入同一 `v0.1.0` 发布提交，`master` 哈希由 `956737a` 更新为 `d9e44f2`，`preview` 变基到新基线；开源协议文本与许可证声明更新，代码树仅新增仓库文件与元数据。原 22 条开发提交保留在本地备份分支 `dev/pre-normalization-2026-12`（规范化前原始历史，不推送、可删）；推送前备份分支 `backup/pre-github-master-2026-12-28` / `backup/pre-github-preview-2026-12-28` 保留并入开源文件前的引用。仓库 `origin` 指向 `https://github.com/ko-eika/frpcert.git`，2026-12-28 已完成首次推送（`master`=`d9e44f2` + `v0.1.0`、`preview`=`88a9406`；默认分支 `master`；本地已设置 upstream 跟踪 `origin/master`、`origin/preview`）。

## 6. AI 助手提交检查清单

1. 确认当前分支：`preview` 日常提交；`master` 只提交里程碑转正的单条发布提交。
2. 描述符合 `<type>(<scope>): <subject>`；`master` 的 scope 必为正式版本号且无 `-alpha` / `-beta` / `-rc`。
3. type 与改动性质匹配。
4. 版本级别按 §0 判定（不兼容 → MAJOR；向后兼容新功能 → MINOR；仅修复 → PATCH；多类按最高级计）。
5. 提交前检查通过：`cd web && npm run build`、`cargo test --all-targets --locked`、`cargo clippy --all-targets --locked -- -D warnings`、`cargo fmt --all -- --check`（只改文档时至少确认未破坏构建）。
6. 未把 `.env`、`data/`、私钥、临时脚本、`target/`、`web/dist/`、`web/node_modules/` 纳入提交。
7. 里程碑转正时：版本号同步、`master` 单条发布提交、附注标签、`preview` 已同步 `master`。
