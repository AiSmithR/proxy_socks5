use crate::config::ProxyConfig;
use crate::proxy::ProxyConverter;
use anyhow::Result;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::signal;
use tokio::sync::Semaphore;

/// SOCKS5 代理服务器
pub struct ProxyServer {
    config: ProxyConfig,
    converter: Arc<ProxyConverter>,
    connection_count: Arc<AtomicUsize>,
    connection_semaphore: Arc<Semaphore>,
}

impl ProxyServer {
    /// 创建新的代理服务器
    pub fn new(config: ProxyConfig) -> Result<Self> {
        // 验证配置
        config.validate()?;
        
        let converter = Arc::new(ProxyConverter::new(config.clone()));
        let connection_count = Arc::new(AtomicUsize::new(0));
        let connection_semaphore = Arc::new(Semaphore::new(config.max_connections));
        
        Ok(Self {
            config,
            converter,
            connection_count,
            connection_semaphore,
        })
    }
    
    /// 启动代理服务器
    pub async fn start(&self) -> Result<()> {
        log::info!("启动SOCKS5代理服务器...");
        log::info!("监听地址: {}", self.config.socks5_bind_addr);
        log::info!("HTTP代理: {}", self.config.http_proxy_addr);
        log::info!("最大连接数: {}", self.config.max_connections);

        // 绑定监听地址
        let listener = TcpListener::bind(&self.config.socks5_bind_addr).await?;
        log::info!("服务器启动成功，等待客户端连接...");

        // 启动统计任务
        let _stats_handle = self.start_stats_task();

        // 主循环：接受客户端连接
        loop {
            tokio::select! {
                // 处理新的客户端连接
                result = listener.accept() => {
                    match result {
                        Ok((stream, addr)) => {
                            // 检查连接数限制
                            if let Ok(permit) = self.connection_semaphore.clone().try_acquire_owned() {
                                let converter = self.converter.clone();
                                let connection_count = self.connection_count.clone();
                                
                                // 增加连接计数
                                connection_count.fetch_add(1, Ordering::Relaxed);
                                
                                // 在新任务中处理客户端连接
                                tokio::spawn(async move {
                                    log::debug!("接受来自 {} 的连接", addr);
                                    
                                    // 处理客户端连接
                                    if let Err(e) = converter.handle_client(stream).await {
                                        log::error!("处理客户端连接失败: {}", e);
                                    }
                                    
                                    // 减少连接计数
                                    connection_count.fetch_sub(1, Ordering::Relaxed);
                                    log::debug!("连接 {} 已关闭", addr);
                                    
                                    // 释放信号量许可
                                    drop(permit);
                                });
                            } else {
                                log::warn!("达到最大连接数限制，拒绝新连接: {}", addr);
                                // 直接关闭连接
                                drop(stream);
                            }
                        }
                        Err(e) => {
                            log::error!("接受连接失败: {}", e);
                        }
                    }
                }
                
                // 处理系统信号（优雅关闭）
                _ = signal::ctrl_c() => {
                    log::info!("收到关闭信号，正在优雅关闭服务器...");
                    break;
                }
            }
        }

        log::info!("代理服务器已关闭");
        Ok(())
    }

    /// 启动代理服务器主循环（别名方法）
    pub async fn run(&self) -> Result<()> {
        self.start().await
    }
    
    /// 启动统计信息打印任务
    fn start_stats_task(&self) -> tokio::task::JoinHandle<()> {
        let connection_count = Arc::clone(&self.connection_count);
        let max_connections = self.config.max_connections;
        
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(60));
            
            loop {
                interval.tick().await;
                let current_connections = connection_count.load(Ordering::Relaxed);
                log::info!(
                    "服务器状态 - 当前连接: {}/{}, 使用率: {:.1}%",
                    current_connections,
                    max_connections,
                    (current_connections as f64 / max_connections as f64) * 100.0
                );
            }
        })
    }
    
    /// 获取当前连接数统计
    pub fn get_connection_count(&self) -> usize {
        self.connection_count.load(Ordering::Relaxed)
    }

    /// 获取配置引用
    pub fn get_config(&self) -> &ProxyConfig {
        &self.config
    }

    /// 获取服务器绑定地址（用于测试）
    pub async fn get_bind_addr(&self) -> Result<String> {
        // 返回绑定地址的字符串表示
        Ok(self.config.socks5_bind_addr.clone())
    }

    /// 优雅关闭服务器
    pub async fn shutdown(&self) -> Result<()> {
        log::info!("正在关闭代理服务器...");
        // 这里应该实现优雅关闭逻辑
        // 等待现有连接完成，拒绝新连接
        Ok(())
    }
}

/// 优雅关闭处理器
pub struct GracefulShutdown {
    server: Arc<ProxyServer>,
}

impl GracefulShutdown {
    /// 创建优雅关闭处理器
    pub fn new(server: Arc<ProxyServer>) -> Self {
        Self { server }
    }
    
    /// 等待关闭信号并执行优雅关闭
    pub async fn wait_for_shutdown(&self) -> Result<()> {
        // 等待 Ctrl+C 信号
        signal::ctrl_c().await?;
        
        log::info!("开始优雅关闭...");
        
        // 等待所有连接关闭（最多等待30秒）
        let mut wait_time = 0;
        while self.server.get_connection_count() > 0 && wait_time < 30 {
            log::info!(
                "等待 {} 个连接关闭... ({}/30秒)",
                self.server.get_connection_count(),
                wait_time
            );
            tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
            wait_time += 1;
        }
        
        if self.server.get_connection_count() > 0 {
            log::warn!(
                "强制关闭，仍有 {} 个连接未关闭",
                self.server.get_connection_count()
            );
        } else {
            log::info!("所有连接已关闭");
        }
        
        log::info!("服务器已关闭");
        Ok(())
    }
}