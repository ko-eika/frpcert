# 文档归档索引

本目录保存历史快照（原始规划稿、已瘦身的详细记录）。**只读，不再修改**；当前有效文档是上一级的 `PLAN.md`、`PROGRESS.md`、`DEPLOY.md`、`STANDARDS.md`、`PITFALLS.md` 与仓库根的 `README.md`、`AGENTS.md`、`CONTRIBUTING.md`。

| 文件 | 原位置 | 归档日期 | 内容 |
|---|---|---|---|
| `PLAN-2026-12-24-original.md` | `docs/PLAN.md` | 2026-12-24 | v1 原始规划稿（需求、架构、数据模型、API 草案、里程碑） |
| `PROGRESS-2026-12-26-full.md` | `docs/PROGRESS.md` | 2026-12-27 | 2026-12-26 及之前的逐条详细记录（每批改动、完整测试清单、踩坑过程） |
| `PROGRESS-2026-12.md` | `docs/PROGRESS.md` 第 3 节 | 2026-12-28 | 2026-12-27 ~ 12-28 验证记录（各轮改动、测试数量、部署与实机验证过程） |

归档规则：

- 命名 `原名-YYYY-MM-DD.md`（按月归档的进度流水用 `PROGRESS-YYYY-MM.md`）。
- 用 `git mv` 移动已跟踪文件以保留历史，然后在本表登记。
- 归档文件不更新内容；若其中信息仍有价值，先提炼进现行文档再归档。
