# 运行镜像：基于宿主已有的 ubuntu:latest（不拉取 Docker Hub），二进制由本机交叉编译后上传
# 不再内置 frpc：首次使用请在「服务管理」页挑选合适版本并下载（SHA-256 校验 + frpc -v 核对）。
# 内置 nginx（可选功能，默认关闭）：安装 nginx 与 stream 动态模块（libnginx-mod-stream），支持 TCP 端口代理。
FROM ubuntu:latest

COPY frpcert /usr/local/bin/frpcert
COPY ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY Shanghai /usr/share/zoneinfo/Asia/Shanghai

RUN apt-get update \
 && apt-get install -y --no-install-recommends nginx libnginx-mod-stream \
 && rm -rf /var/lib/apt/lists/* \
 && chmod 0755 /usr/local/bin/frpcert \
 && chmod 0644 /etc/ssl/certs/ca-certificates.crt /usr/share/zoneinfo/Asia/Shanghai \
 && mkdir -p /data /usr/share/zoneinfo/Asia \
 && groupadd --gid 9999 frpcert \
 && useradd --uid 9999 --gid 9999 --create-home --home-dir /home/frpcert --shell /usr/sbin/nologin frpcert \
 && chown -R 9999:9999 /data

EXPOSE 8100
VOLUME ["/data"]
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD ["/usr/local/bin/frpcert", "healthcheck"]

# 非 root 运行（uid/gid 9999）。挂载的 /data 需属于 9999；部署脚本会在启动前用临时容器修正属主。
USER 9999:9999

ENTRYPOINT ["/usr/local/bin/frpcert"]
CMD ["serve"]
