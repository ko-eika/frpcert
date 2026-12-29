# FrpCert 部署手册

> 更新：2026-12-29（端口重新分配：面板监听由 `0.0.0.0:8090` 调整为 `0.0.0.0:8100`，内置 nginx 反代上游同步；同机 EikaBill 面板为 `8101`，两者连续且 frpcert < ebill；`8443` / `8389` 保持不变）。当前生产环境：**evo**（`192.168.1.8`），面板 `http://192.168.1.8:8100/frpcert/`（`BASE_PATH` 默认 `/frpcert`，显式设 `BASE_PATH=/` 可挂到根路径）。

## 1. 产物说明

- 前端（Vue3 构建产物 `web/dist`）通过 `rust-embed` **嵌入** `frpcert` 二进制，所以实际运行只需要一个 `frpcert` 可执行文件。
- 运行镜像里另外需要：CA 证书、时区文件，以及可选内置 nginx 所需的 `nginx` + `libnginx-mod-stream`（仓库 `Dockerfile` 与 evo `image/Dockerfile` 均已安装；不启用 nginx 时不启动任何 nginx 进程）。系统 apt 版 nginx 是默认选项，也可在「反代服务」页「使用的 Nginx」下拉里从 nginx.org Ubuntu 包目录（默认源，界面可配多条下载源）下载托管版本到 `/data/nginx/versions/<x.y.z>/nginx` 并切换（官方包内建 stream 模块时自动不再写 `load_module`；切换失败自动回滚；正在使用中的版本不可删）。**不再预装 frpc**（也没有入口脚本）：首次启动后到「穿透服务」页的版本下拉里挑选合适版本点「安装并使用」，由程序从默认 GitHub 官方源（或界面「配置下载源」里自定义的源）下载、校验并安装到 `/data/frpc/versions/<x.y.z>/frpc`，之后应用/重启遇到未安装版本会自动下载安装。
- 数据全部在 `/data`（宿主机 `./data`）：`app.db`、`certs/`、`acme/`、`frpc.toml`(.bak)、`frpc/versions/`；启用内置 nginx 后另有 `nginx/nginx.conf(.bak)`、`nginx/nginx.pid`、`nginx/logs/`、`nginx/tmp/`、`nginx/modules/`（系统版 stream 模块复制）与 `nginx/versions/<x.y.z>/nginx`（托管下载的 nginx 版本）。**备份 `data/` 即可**；`.env` 单独备份。
- 仓库里的 `Dockerfile` 是标准多阶段构建（node → rust → debian-slim），用于有 Docker 的 Linux 环境从源码完整构建；evo 当前使用第 3 节的「本机交叉编译 + 轻量镜像」方式。

## 2. evo 部署目录结构

```
/vol1/1000/docker/frpcert/
├── deploy.sh               # 构建镜像 + docker run 启动（保留 .env 的环境变量顺序）
├── .env                    # 0600：必需（ADMIN_USER / ADMIN_PASSWORD / SESSION_SECRET）+ 启动参数（LISTEN_ADDR / DATA_DIR / BASE_PATH / TZ），共 7 项；其余配置都在系统设置的数据库里
├── image/                  # 构建上下文（二进制 + CA + 时区；nginx 在镜像内 apt 安装）
│   ├── Dockerfile          # FROM ubuntu:latest，COPY frpcert / CA / 时区 + apt 安装 nginx libnginx-mod-stream，ENTRYPOINT frpcert（与仓库 image/Dockerfile 一致）
│   ├── frpcert             # 本机交叉编译的最新二进制
│   ├── ca-certificates.crt
│   └── Shanghai
└── data/                   # 持久化数据（挂载为容器 /data）
    ├── app.db
    ├── certs/
    ├── frpc/
    ├── frpc.toml
    ├── frpc.toml.bak
    └── nginx/              # 仅启用内置 nginx 后生成：nginx.conf(.bak)、logs/、tmp/、nginx.pid、modules/（系统 stream 模块）、versions/<x.y.z>/nginx（托管版本）
```

> 2026-12-27 已清理：`app/`（旧源码副本）、`image/frpcert.bak-*` 历史二进制、`frpcert:prev-*` 旧镜像标签、`/tmp` 下部署临时文件。镜像只保留 `frpcert:latest`。evo 已改用 `deploy.sh`（`docker run --env-file`）启动，原 `docker-compose.yml` 已移除。
>
> 2026-12-28 统一：`image/Dockerfile` 已纳入仓库 `image/`（`image/.gitignore` 只放行 `Dockerfile` 与自身；二进制、CA、时区仍由发布流程上传，不入库）；该方式为两个项目统一的生产发布方式，EikaBill 亦相同。

## 3. 发布步骤（当前 evo 方式）

### 3.1 本机准备（macOS arm64 → Linux x86_64）

1. 构建前端并跑测试：

   ```bash
   cd <frpcert 仓库根目录>
   (cd web && npm run build)
   cargo test --all-targets
   cargo clippy --all-targets
   ```

2. 交叉编译 musl 静态二进制（首次需要下载工具链到 `/tmp/x86_64-musl-toolchain`）：

   ```bash
   mkdir -p /tmp/x86_64-musl-toolchain && cd /tmp/x86_64-musl-toolchain
   curl -fsSL -o tc.tar.gz https://github.com/messense/homebrew-macos-cross-toolchains/releases/download/v15.2.0/x86_64-unknown-linux-musl-aarch64-darwin.tar.gz
   tar xzf tc.tar.gz && cd <frpcert 仓库根目录>

   export PATH="/tmp/x86_64-musl-toolchain/x86_64-unknown-linux-musl/bin:$PATH"
   export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=/tmp/x86_64-musl-toolchain/x86_64-unknown-linux-musl/bin/x86_64-unknown-linux-musl-gcc
   export CC_x86_64_unknown_linux_musl=x86_64-unknown-linux-musl-gcc
   export AR_x86_64_unknown_linux_musl=x86_64-unknown-linux-musl-ar
   cargo build --release --target x86_64-unknown-linux-musl
   ls -lh target/x86_64-unknown-linux-musl/release/frpcert
   ```

### 3.2 上传到 evo

通过 MeatShell（`upload_file`）或 scp 把 `target/x86_64-unknown-linux-musl/release/frpcert` 上传到 `/vol1/1000/docker/frpcert/image/frpcert`（覆盖旧文件）。如担心回滚，可先 `docker tag frpcert:latest frpcert:prev`（成功后删除该标签即可，不要长期堆积历史备份）。

### 3.3 在 evo 上重建并启动

```bash
cd /vol1/1000/docker/frpcert
./deploy.sh
docker ps --filter name=frpcert            # 应为 Up ... (healthy)
curl -fsS http://127.0.0.1:8100/api/healthz # {"status":"ok",...}
```

- `deploy.sh` 会 `docker build -t frpcert:latest ./image`（仓库根目录则为 `.`），先用临时容器把 `./data` 属主修正为 `10001:10001`（`docker run --rm --user 0:0 -v $(pwd)/data:/data --entrypoint chown frpcert:latest -R 10001:10001 /data`），再 `docker rm -f frpcert` 并以 `--user 10001:10001` 执行 `docker run -d --name frpcert --restart unless-stopped --network host --env-file <临时文件> -v $(pwd)/data:/data --health-cmd ... frpcert:latest`（临时文件由 `.env` 去掉外层引号生成，使用后自动删除）。仓库与 evo 共用同一份脚本。容器以**非 root（uid/gid 10001）**运行，frpcert 及其子进程（frpc、nginx）均为该用户。
- **为什么不用 docker compose 启动**：Docker Compose v2 会把 `environment` / `env_file` 转成 Go map 再下发，容器 `Config.Env` 的顺序每次创建都会随机变化（Docker UI「环境变量」列表看到的乱序就来自这里）。`docker run --env-file` 会保留 `.env` 的行顺序，因此 Docker UI 里顺序固定为「必需 → 启动参数」，与 `.env` 分组一致（共 7 项；其余配置都在系统设置里，不再有云凭证 / ACME / 续签 / 检查间隔等环境变量）。`.env` 里的值可以用单/双引号包裹（如含 `$` 的 `ADMIN_PASSWORD`），`deploy.sh` 会按 compose 规则去掉外层引号；不要在 `.env` 里写行内注释。仓库已移除 `docker-compose.yml`，evo 部署目录也没有该文件。
- 镜像不预装任何 frpc 版本：首次启动后在面板「穿透服务」页的版本下拉里挑选合适的版本点「安装并使用」下载安装。
- 面板里重新选择 / 下载的 frpc 版本会装在 `/data/frpc/versions/<x.y.z>/frpc`，重启容器后保留。
- 回滚：替换回旧 `image/frpcert` 后重新 `./deploy.sh`（不要长期堆积历史备份）；数据目录不受影响。
- 统一用 `./deploy.sh`（`docker run --env-file`）重建容器，不要用 docker compose，否则环境变量顺序会再次随机化。

### 3.4 更新后检查

- 首页 / 穿透服务：frpc 运行中，最近应用成功。
- 反代服务（若已启用）：运行状态「运行中」、最近应用成功（保存配置时为「已应用并平滑重载 nginx」，master PID 不变）、`nginx.conf` 预览为「已应用」、错误日志无新错误；「使用的 Nginx」下拉显示当前版本（evo 当前为**托管版本 nginx 1.30.9**，`/data/nginx/versions/1.30.9/nginx`，`nginx.conf` 无 `load_module`；系统 apt 版为 1.28.3，切回时自动恢复加载 `libnginx-mod-stream`），「配置下载源」弹窗可维护多条源（默认稳定版，预设主线版），「可安装版本」显示实时索引；监听端口：HTTP 仅 `127.0.0.1:8443`（可在页面修改），TCP 代理按配置监听（如 `0.0.0.0:8389`，evo 当前 `EVO-WIN-RDP` → `192.168.1.5:3389`）。切换 nginx 版本/保存下载源后页面片刻后自动刷新状态。
- 端口说明：evo 上旧独立 `nginx` 容器已 `docker update --restart=no nginx` 并 `docker stop nginx`（配置目录 `/vol1/1000/docker/nginx` 保留）；8443 与 8389 现由 `frpcert` 容器内 nginx 监听，**不要同时启动旧 `nginx` 容器**（端口冲突）。回滚：先在「反代服务」停用内置 nginx（frpc 恢复两域名直连 `127.0.0.1:80`），再 `docker update --restart=always nginx && docker start nginx`。
- 面板端口重新分配（2026-12-29）：frpcert 面板 `8100`（原 `8090`）、EikaBill `8101`（原 `3000`），内置 nginx 站点 `app.koeika.cn` 的 `/frpcert` 上游为 `http://127.0.0.1:8100`、`/ebill` 上游为 `http://127.0.0.1:8101`；`8443`（回环 HTTPS 后端）与 `8389`（TCP RDP 映射）不变。
- 穿透服务「代理配置」：自动生成与自定义代理条目、类型标签、启停状态正常。
- 域名管理：证书状态有效（自定义上传证书 70 天左右到期，到期前重新上传）；列表显示 DNS 服务商；行内「同步」可打开同步目标抽屉（无目标时为空列表）；需真实云凭证与测试域名后再验证自动签发与证书同步。
- 系统设置：配置引导与「云平台 API 凭证」卡里的阿里云 / 腾讯云状态正确（未配置显示未配置，来源提示正确）；启动配置（.env）卡只显示启动参数。
- 日志列表无异常 error。

## 4. 标准 Dockerfile 构建（备选 / 其他 Linux 主机）

```bash
cp .env.example .env && chmod 600 .env
docker build -t frpcert:latest .          # 多阶段：web(npm ci+build) → rust(cargo build --release --locked) → debian-slim
read -s "?管理员密码: " PW; printf %s "$PW" | docker run --rm -i frpcert:latest hash-password   # 填到 ADMIN_PASSWORD（输出已带 {argon2} 前缀）
# 再填 SESSION_SECRET 等启动参数；云 API 凭证启动后到「系统设置」填
./deploy.sh                               # docker run --env-file 启动（固定环境变量顺序）
curl -fsS http://127.0.0.1:8100/api/healthz
```

- 统一用 `deploy.sh`（`docker build` + `docker run --env-file`）启动，仓库不再提供 `docker-compose.yml`；环境变量顺序与 `.env` 一致（原因见 §3.3）。
- 镜像不再预装 frpc：构建只需访问 npm / crates（rsproxy），不需要下载 GitHub releases；首次使用在面板里挑选版本下载即可（默认 GitHub 官方源，可在「配置下载源」里加镜像/加速源按序回退）。
- 该方式尚未在本项目的开发机验证（开发机无 Docker）；首次在 Linux 主机使用时按 README「故障排查」核对 `.env` 与数据目录权限。

## 5. 备份与恢复

```bash
# 备份（建议短暂停服，确保 SQLite WAL 合并）
cd /vol1/1000/docker/frpcert
docker stop frpcert
tar -czf /vol1/backup/frpcert-data-$(date +%F).tar.gz data
cp .env /vol1/backup/frpcert-env-$(date +%F).bak && chmod 600 /vol1/backup/frpcert-env-$(date +%F).bak
docker start frpcert

# 恢复
docker stop frpcert
mv data data.broken.$(date +%s)
tar -xzf frpcert-data-<日期>.tar.gz
docker start frpcert
```

- `data/app.db` 可用 `sqlite3 data/app.db ".backup ..."` 做热备份；不要直接 `cp` 正在写入的 WAL 库。
- `.env` 含 `SESSION_SECRET`、阿里云 AK/SK 与腾讯云 API 密钥，单独保管，不与数据包混放。
- 切勿把 `.env`、`data/`、私钥提交到 git。

## 6. 常见故障

| 现象 | 处理 |
|---|---|
| 容器反复重启 | `docker logs frpcert --tail 100`；检查 `.env` 必填项、`/data` 权限 |
| Docker UI 环境变量顺序乱了 | 用 `/vol1/1000/docker/frpcert/deploy.sh`（内部 `docker run --env-file`）重建，顺序与 `.env` 行顺序一致；不要用 docker compose 启动（Compose v2 会随机化环境变量顺序） |
| 健康检查失败 | 容器内 `frpcert healthcheck` 请求 `http://127.0.0.1:8100/api/healthz`；确认没有其他进程占用 8100 |
| frpc 未运行 | 穿透服务页看「最近应用」；检查 frps 地址/端口/token 是否与旧配置一致；未选择 frpc 版本时到右上角版本下拉里挑选并「安装并使用」；版本已选未安装时应用/重启会自动下载安装，下载失败看错误里的源地址与原因 |
| 修改后未生效 | 查看最近应用消息与日志列表；verify 失败不会替换现有配置；无证书的启用域名会被跳过 |
| 证书即将到期（自定义上传） | 在域名管理行内点「上传」重新上传覆盖 SAN 的新证书 |
| 自动签发失败 | 检查「系统设置 → 云平台 API 凭证」里对应 DNS 服务商的凭证（阿里云 AK/SK 云解析权限，或腾讯云 SecretId/SecretKey DNSPod 权限；凭证只存在系统设置里），以及域名里选择的「DNS 服务商」是否一致；看域名详情里的最后错误 |
| 同步目标失败 | 域名管理 → 行内「同步」看目标错误摘要与日志列表；核对目标所属云平台的凭证、权限与目标配置（加速域名 / SLB 或 CLB 实例与监听 / 地域），修复后点「立即同步」 |
| 升级后数据表变更 | 重启容器时自动执行 `migrations/0005_dns_provider_and_deploy_targets.sql`（`domains.dns_provider` 默认 `aliyun`，新建 `deploy_targets` 表）；现有域名默认走阿里云云解析，无需手工操作 |
