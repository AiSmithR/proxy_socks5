use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

/// 代理服务器配置结构
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyConfig {
    /// SOCKS5 服务器监听地址
    pub socks5_bind_addr: String,
    
    /// HTTP 代理池地址
    pub http_proxy_addr: String,
    
    /// 最大并发连接数
    pub max_connections: usize,
    
    /// 连接超时时间（秒）
    pub connection_timeout: u64,
    
    /// 是否启用详细日志
    pub verbose_logging: bool,
    
    /// 缓冲区大小（字节）
    pub buffer_size: usize,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            socks5_bind_addr: "127.0.0.1:8888".to_string(),
            http_proxy_addr: "127.0.0.1:55558".to_string(),
            max_connections: 1000,
            connection_timeout: 30,
            verbose_logging: false,
            buffer_size: 8192,
        }
    }
}

impl ProxyConfig {
    /// 从配置文件加载配置
    pub fn from_file(path: &str) -> anyhow::Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let config: ProxyConfig = toml::from_str(&content)?;
        Ok(config)
    }
    
    /// 保存配置到文件
    pub fn save_to_file(&self, path: &str) -> anyhow::Result<()> {
        let content = toml::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }
    
    /// 验证配置的有效性
    pub fn validate(&self) -> anyhow::Result<()> {
        // 验证SOCKS5监听地址
        self.socks5_bind_addr.parse::<SocketAddr>()
            .map_err(|e| anyhow::anyhow!("无效的SOCKS5监听地址 '{}': {}", self.socks5_bind_addr, e))?;
        
        // 验证HTTP代理地址
        self.http_proxy_addr.parse::<SocketAddr>()
            .map_err(|e| anyhow::anyhow!("无效的HTTP代理地址 '{}': {}", self.http_proxy_addr, e))?;
        
        // 验证最大连接数
        if self.max_connections == 0 {
            return Err(anyhow::anyhow!("最大连接数不能为0"));
        }
        
        // 验证连接超时
        if self.connection_timeout == 0 {
            return Err(anyhow::anyhow!("连接超时不能为0"));
        }
        
        // 验证缓冲区大小
        if self.buffer_size == 0 {
            return Err(anyhow::anyhow!("缓冲区大小不能为0"));
        }
        
        Ok(())
    }
}