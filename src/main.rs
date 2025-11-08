mod config;
mod proxy;
mod server;
mod socks5;

use anyhow::Result;
use config::ProxyConfig;
use server::ProxyServer;
use std::env;
use std::sync::Arc;

/// 初始化日志系统
fn init_logging(verbose: bool) {
    let log_level = if verbose { "debug" } else { "info" };
    
    env::set_var("RUST_LOG", format!("proxy_socks5={}", log_level));
    
    env_logger::Builder::from_default_env()
        .format_timestamp_secs()
        .format_module_path(false)
        .format_target(false)
        .init();
}

/// 打印使用帮助
fn print_help() {
    println!("SOCKS5 到 HTTP 代理转换器");
    println!();
    println!("用法:");
    println!("  proxy_socks5 [选项]");
    println!();
    println!("选项:");
    println!("  -h, --help              显示此帮助信息");
    println!("  -c, --config <文件>     指定配置文件路径");
    println!("  -v, --verbose           启用详细日志输出");
    println!("  --socks5-addr <地址>    SOCKS5监听地址 (默认: 127.0.0.1:8888)");
    println!("  --http-proxy <地址>     HTTP代理池地址 (默认: 127.0.0.1:55558)");
    println!("  --max-conn <数量>       最大并发连接数 (默认: 1000)");
    println!("  --timeout <秒数>        连接超时时间 (默认: 30)");
    println!();
    println!("示例:");
    println!("  proxy_socks5");
    println!("  proxy_socks5 --socks5-addr 0.0.0.0:8888 --http-proxy 127.0.0.1:55558");
    println!("  proxy_socks5 -c config.toml -v");
}

/// 解析命令行参数
fn parse_args() -> Result<(ProxyConfig, bool)> {
    let args: Vec<String> = env::args().collect();
    let mut config = ProxyConfig::default();
    let mut verbose = false;
    let mut i = 1;
    
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                std::process::exit(0);
            }
            "-v" | "--verbose" => {
                verbose = true;
                config.verbose_logging = true;
            }
            "-c" | "--config" => {
                if i + 1 >= args.len() {
                    anyhow::bail!("--config 选项需要指定配置文件路径");
                }
                config = ProxyConfig::from_file(&args[i + 1])?;
                i += 1;
            }
            "--socks5-addr" => {
                if i + 1 >= args.len() {
                    anyhow::bail!("--socks5-addr 选项需要指定地址");
                }
                config.socks5_bind_addr = args[i + 1].parse()?;
                i += 1;
            }
            "--http-proxy" => {
                if i + 1 >= args.len() {
                    anyhow::bail!("--http-proxy 选项需要指定地址");
                }
                config.http_proxy_addr = args[i + 1].parse()?;
                i += 1;
            }
            "--max-conn" => {
                if i + 1 >= args.len() {
                    anyhow::bail!("--max-conn 选项需要指定数量");
                }
                config.max_connections = args[i + 1].parse()?;
                i += 1;
            }
            "--timeout" => {
                if i + 1 >= args.len() {
                    anyhow::bail!("--timeout 选项需要指定秒数");
                }
                config.connection_timeout = args[i + 1].parse()?;
                i += 1;
            }
            arg => {
                anyhow::bail!("未知选项: {}", arg);
            }
        }
        i += 1;
    }
    
    Ok((config, verbose))
}

/// 创建默认配置文件
async fn create_default_config() -> Result<()> {
    let config = ProxyConfig::default();
    config.save_to_file("config.toml")?;
    println!("已创建默认配置文件: config.toml");
    println!("您可以编辑此文件来自定义配置，然后使用 -c config.toml 参数启动服务器");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    // 解析命令行参数
    let (config, verbose) = match parse_args() {
        Ok(result) => result,
        Err(e) => {
            eprintln!("参数解析错误: {}", e);
            eprintln!("使用 --help 查看使用帮助");
            std::process::exit(1);
        }
    };
    
    // 初始化日志系统
    init_logging(verbose);
    
    // 验证配置
    if let Err(e) = config.validate() {
        log::error!("配置验证失败: {}", e);
        std::process::exit(1);
    }
    
    // 打印启动信息
    log::info!("=== SOCKS5 到 HTTP 代理转换器 ===");
    log::info!("版本: {}", env!("CARGO_PKG_VERSION"));
    log::info!("作者: {}", env!("CARGO_PKG_AUTHORS"));
    
    // 创建并启动服务器
    let server = match ProxyServer::new(config) {
        Ok(server) => Arc::new(server),
        Err(e) => {
            log::error!("创建服务器失败: {}", e);
            
            // 如果是地址绑定失败，提供帮助信息
            if e.to_string().contains("地址已被使用") || e.to_string().contains("Address already in use") {
                log::info!("提示: 端口可能已被占用，请检查是否有其他程序在使用相同端口");
                log::info!("或者使用 --socks5-addr 参数指定其他端口");
            }
            
            std::process::exit(1);
        }
    };
    
    // 启动服务器
    if let Err(e) = server.run().await {
        log::error!("服务器运行失败: {}", e);
        std::process::exit(1);
    }
    
    Ok(())
}
