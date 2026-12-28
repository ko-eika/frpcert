# FrpCert 提交与版本规范

本文件是 FrpCert **Git 分支、提交与版本的唯一权威规范**，人工与 AI 助手提交都必须遵守。所有应用遵循同一套分支模型：

- `master` 是主分支，只保留正式里程碑的**单条**发布提交与正式标签；
- `preview` 是日常开发分支，承载细粒度提交与所有预发布（alpha / beta）；
- **主分支不允许出现 alpha、beta、rc**。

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
6. 仓库默认分支已由 `main` 改名为 `master`；2026-12-28 已按本模型建立正式基线：`master` 为单条 `feat(v0.1.0)` 发布提交并打附注标签 `v0.1.0`，`preview` 同步至同一提交；此前 22 条开发提交保留在本地备份分支 `history/dev-2026-12`（不推送，可删除）。
7. 不改写已发布历史；不 push、不改 remote，除非用户明确要求（2026-12-28 规范化时经用户确认统一了历史提交作者并压出 `v0.1.0` 初始正式提交，此后不再改写）。

## 2. 提交描述格式

```
<type>(<scope>): <subject>
```

- **type**（必填，小写）：见下表。
- **scope**（可选）：
  - `master`：**必须**是正式版本号，如 `(v0.1.0)`，不允许 `-alpha` / `-beta`。
  - `preview`：可省略，也可写模块名（如 `(acme)`、`(frpc)`、`(nginx)`、`(web)`、`(docs)`）。
- **subject**（必填）：中文简明描述，不超过 60 字，不用句号结尾，说明「做了什么」而非「改了哪个文件」。
- 需要正文时空一行写 body，说明动机或兼容性影响；破坏性变更在页脚写 `BREAKING CHANGE: ...`。

| type | 使用场景 |
| --- | --- |
| `feat` | 新功能、新接口、新页面、数据模型迁移；master 发布提交固定用 `feat(vX.Y.Z)` |
| `fix` | 修复缺陷 |
| `refactor` | 重构结构 / 内部实现调整，不新增功能也不修 bug |
| `style` | 布局、排版、视觉与文案调整，不改变业务行为 |
| `docs` | 仅文档变更 |
| `chore` | 构建配置、依赖、脚本、工程化与仓库维护 |
| `test` | 新增或修改测试 |
| `perf` | 性能优化 |

示例：

```text
# preview 日常提交
feat(nginx): 支持下载 nginx.org 托管版本
fix(acme): 修复 DNS-01 传播检查在无 IPv6 出口时超时
docs: 重整项目文档并统一分支规范

# preview 预发布标签（只打在 preview）
git tag -a v0.1.0-beta.1 -m v0.1.0-beta.1

# master 里程碑发布提交（唯一形式）
feat(v0.1.0): 首个正式版本（v1 功能 + 内置 Nginx + 托管版本管理）
git tag -a v0.1.0 -m v0.1.0
```

禁止无类型前缀的提交（如「更新」「修复 bug」）、禁止 `master` 上无正式版本 scope 或带 `-alpha` / `-beta` / `-rc` 的记录、禁止一次提交混杂无关改动。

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
git commit -m "feat(v0.1.0): <里程碑摘要>"
git tag -a v0.1.0 -m v0.1.0

# 4. preview 同步 master
git checkout preview
git merge --ff-only master                              # 不可 ff 时：git reset --hard master
git diff master preview                                 # 应为空
```

- 标签一律附注标签（`git tag -a`），只从被验证的发布提交上打。
- 首个正式转正前，仓库无任何标签；`master` 与 `preview` 同点，转正时直接把当前 `preview` 压成 `feat(v0.1.0)`（或按实际里程碑号）即可。

## 4. 版本规则

- 版本号 `vMAJOR.MINOR.PATCH`（预发布加 `-alpha.N` / `-beta.N` / `-rc.N`），需同步：`Cargo.toml` 的 `version`、`web/package.json` 的 `version`，以及 `Cargo.lock` / `web/package-lock.json`（`cargo check` / `npm install --package-lock-only` 同步）。
- 数据库迁移为编号文件 `migrations/000N_*.sql`，追加迁移即视为结构变更，在里程碑说明中标注编号。
- 新增可单独交付的功能集 → 递增 `MINOR`；仅修复微调 → 递增 `PATCH`；较大迭代先发 `alpha.N` / `beta.N` 再转正。
- 不兼容的 API / 配置 / 数据变更属于 `MAJOR` 或 `BREAKING CHANGE`，须在提交页脚注明并在 `docs/PLAN.md` 记录。
- 当前 `Cargo.toml` / `web/package.json` 为 `0.1.0`，尚无正式标签；首次转正使用哪个版本号以里程碑内容为准（如 `v0.1.0` 或 `v0.2.0`）。

## 5. 里程碑历史

| 版本标签 | 里程碑内容 | 状态 |
| --- | --- | --- |
| `v0.1.0`（待转正） | v1 功能、阶段二 / 阶段三（多 DNS、云证书同步、系统设置热生效）、内置 Nginx、nginx / frpc 托管版本、Webhook 通知 | 当前 `preview` 已包含，待首次转正 |

## 6. AI 助手提交检查清单

1. 确认当前分支：`preview` 日常提交；`master` 只提交里程碑转正的单条发布提交。
2. 描述符合 `<type>(<scope>): <subject>`；`master` 的 scope 必为正式版本号且无 `-alpha` / `-beta` / `-rc`。
3. type 与改动性质匹配。
4. 提交前检查通过：`cd web && npm run build`、`cargo test --all-targets`、`cargo clippy --all-targets`（只改文档时至少确认未破坏构建）。
5. 未把 `.env`、`data/`、私钥、临时脚本、`target/`、`web/dist/`、`web/node_modules/` 纳入提交。
6. 里程碑转正时：版本号同步、`master` 单条发布提交、附注标签、`preview` 已同步 `master`。
