//! Staging 签发 spike：用 instant-acme + 阿里云 DNS-01 给指定域名签一张 Let's Encrypt 证书。
//!
//! AK/SK 从 `.env` 或环境变量读取（`ALI_KEY` / `ALI_SECRET`），不要写在命令行里。
//!
//! ```text
//! cargo run --bin frpcert-spike -- --domain app.example.com --check-only
//! cargo run --bin frpcert-spike -- --domain app.example.com --extra '*.example.com'
//! cargo run --bin frpcert-spike -- --domain app.example.com --production
//! ```

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use frpcert::acme::alidns::{AliyunDns, challenge_fqdn};
use frpcert::acme::instant::InstantAcmeProvider;
use frpcert::acme::{CertProvider, DnsProviderKind, IssueRequest};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "frpcert-spike",
    about = "Let's Encrypt 签发 spike（instant-acme + 阿里云 DNS-01）"
)]
struct Args {
    /// 主域名（需已接入阿里云云解析）
    #[arg(long)]
    domain: String,

    /// 附加 SAN，可用逗号分隔或重复传入，可含泛域名
    #[arg(long, value_delimiter = ',')]
    extra: Vec<String>,

    /// 使用 Let's Encrypt 生产环境（默认 staging）
    #[arg(long)]
    production: bool,

    /// 只做只读检查：解析托管主域名并列出 _acme-challenge 的 TXT 记录，不签发
    #[arg(long)]
    check_only: bool,

    /// 证书输出根目录，证书写到 <out>/<domain>/
    #[arg(long, default_value = ".spike/certs")]
    out: PathBuf,

    /// ACME 账户文件目录
    #[arg(long, default_value = ".spike/acme")]
    account_dir: PathBuf,

    /// ACME 联系邮箱（可选）
    #[arg(long)]
    email: Option<String>,

    /// 等待 DNS 记录传播的最长时间（秒）
    #[arg(long, default_value_t = 300)]
    propagation_timeout: u64,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let dns = AliyunDns::from_env()?;

    if args.check_only {
        let fqdn = challenge_fqdn(&args.domain);
        let location = dns.resolve_location(&fqdn).await?;
        println!("托管主域名: {}", location.zone);
        println!("主机记录:   {}", location.rr);
        println!("完整记录名: {}", location.fqdn());
        let records = dns.list_txt(&location).await?;
        println!("当前 TXT 记录: {} 条", records.len());
        for record in records {
            println!(
                "  RecordId={} value={} status={} ttl={:?}",
                record.record_id, record.value, record.status, record.ttl
            );
        }
        return Ok(());
    }

    let mut providers: HashMap<DnsProviderKind, Arc<dyn frpcert::acme::DnsChallenge>> =
        HashMap::new();
    providers.insert(DnsProviderKind::Aliyun, Arc::new(dns));
    let provider = InstantAcmeProvider::new(providers, &args.account_dir);
    let request = IssueRequest {
        domain: args.domain.clone(),
        extra_domains: args.extra.clone(),
        out_dir: args.out.join(&args.domain),
        staging: !args.production,
        email: args.email.clone(),
        propagation_timeout: Duration::from_secs(args.propagation_timeout),
        dns_provider: DnsProviderKind::Aliyun,
    };
    let cert = provider.issue(&request).await?;

    let environment = if request.staging {
        "staging"
    } else {
        "production"
    };
    println!("签发成功（{environment}）");
    println!("  SAN:       {}", cert.sans.join(", "));
    println!("  颁发者:    {}", cert.issuer);
    println!("  序列号:    {}", cert.serial);
    println!("  notBefore: {}", cert.not_before);
    println!("  notAfter:  {}", cert.not_after);
    println!("  fullchain: {}", cert.fullchain.display());
    println!("  privkey:   {}", cert.privkey.display());
    println!("  cert:      {}", cert.cert.display());
    println!("  chain:     {}", cert.chain.display());
    Ok(())
}
