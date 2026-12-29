#!/bin/sh
# 构建镜像并用 docker run 直接启动（不使用 docker compose）。
# 注意：Docker Compose v2 会把环境变量转成 map 再下发，容器里的环境变量顺序每次重建都会随机变化；
# 这里用 `docker run --env-file` 启动，容器内环境变量顺序与 .env 文件顺序一致（必需 → 启动参数 → 可选兜底）。
# .env 里的值允许用单/双引号包裹（如含 $ 的 ADMIN_PASSWORD），启动前会按 compose 的规则去掉外层引号写入临时文件。
# 用法：在仓库根目录（Dockerfile 在根目录）或 evo 部署目录（image/Dockerfile）执行 ./deploy.sh。
set -e
cd "$(dirname "$0")"

if [ -f Dockerfile ]; then
  # 仓库根：标准多阶段 Dockerfile（从源码构建）
  BUILD_CONTEXT=.
elif [ -f image/Dockerfile ]; then
  # 部署目录：image/ 轻量镜像（预编译二进制）
  BUILD_CONTEXT=./image
else
  echo "找不到 Dockerfile（仓库根标准 Dockerfile 或部署目录 image/Dockerfile）" >&2
  exit 1
fi

if [ ! -f .env ]; then
  echo ".env 不存在：请先 cp .env.example .env 并填写必需项" >&2
  exit 1
fi

docker build -t frpcert:latest "$BUILD_CONTEXT"

TMP_ENV=$(mktemp)
trap 'rm -f "$TMP_ENV"' EXIT
python3 - "$TMP_ENV" <<'PY'
import sys

dst = sys.argv[1]
lines = []
with open(".env", encoding="utf-8") as f:
    for raw in f:
        line = raw.rstrip("\r\n")
        s = line.strip()
        if not s or s.startswith("#") or "=" not in s:
            continue
        key, value = s.split("=", 1)
        key = key.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in ("'", '"'):
            value = value[1:-1]
        lines.append(f"{key}={value}\n")
with open(dst, "w", encoding="utf-8") as f:
    f.writelines(lines)
PY
chmod 600 "$TMP_ENV"

mkdir -p data
# 非 root 运行（镜像内 USER 10001:10001）：启动前先用临时容器把挂载的数据目录属主修正为 10001，
# 这样从旧版（root 运行）升级或首次部署都不需要宿主机上有 root 权限。
docker run --rm --user 0:0 -v "$(pwd)/data:/data" --entrypoint chown frpcert:latest -R 10001:10001 /data

docker rm -f frpcert >/dev/null 2>&1 || true
docker run -d \
  --name frpcert \
  --restart unless-stopped \
  --network host \
  --user 10001:10001 \
  --env-file "$TMP_ENV" \
  -v "$(pwd)/data:/data" \
  --health-cmd "/usr/local/bin/frpcert healthcheck" \
  --health-interval 30s \
  --health-timeout 5s \
  --health-retries 3 \
  --health-start-period 10s \
  frpcert:latest
