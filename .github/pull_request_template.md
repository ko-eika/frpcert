## 变更说明

<!-- 简述本次变更的内容与动机 -->

## 检查清单

- [ ] 提交描述符合 `CONTRIBUTING.md` 规范（`<type>(<scope>): <subject>`）
- [ ] 已运行 `cd web && npm run typecheck`
- [ ] 已运行 `cd web && npm run build`，涉及后端时运行 `cargo test --release --locked --all-targets`
- [ ] 未提交 `data/`、`.env`、证书 / 私钥、云平台凭证或临时脚本
- [ ] 涉及数据库迁移、`frpc.toml` / `nginx.conf` 生成规则变更时已更新对应文档与版本号
