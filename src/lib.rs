//! # SOCKS5 到 HTTP 代理转换器
//! 
//! 这是一个高性能的 SOCKS5 到 HTTP 代理协议转换器，使用 Rust 编写。
//! 它将 HTTP 代理池转换为 SOCKS5 协议接口，支持高并发连接和透明数据转发。
//! 
//! ## 主要功能
//! 
//! - **协议转换**: 将 SOCKS5 请求转换为 HTTP CONNECT 请求
//! - **高性能**: 基于 Tokio 异步运行时，支持数千并发连接
//! - **透明代理**: 对客户端完全透明的协议转换
//! - **连接管理**: 智能连接池和资源管理
//! - **错误处理**: 完善的错误处理和状态映射
//! 
//! ## 使用示例
//! 
//! ```rust,no_run
//! use proxy_socks5::{config::ProxyConfig, server::ProxyServer};
//! use std::sync::Arc;
//! 
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     // 创建配置
//!     let config = ProxyConfig {
//!         socks5_bind_addr: "127.0.0.1:8888".to_string(),
//!         http_proxy_addr: "127.0.0.1:55558".to_string(),
//!         max_connections: 1000,
//!         connection_timeout: 30,
//!         verbose_logging: true,
//!         buffer_size: 8192,
//!     };
//! 
//!     // 验证配置
//!     config.validate()?;
//! 
//!     // 创建并启动服务器
//!     let server = Arc::new(ProxyServer::new(config));
//!     server.start().await?;
//! 
//!     Ok(())
//! }
//! ```
//! 
//! ## 架构概述
//! 
//! ```text
//! ┌─────────────────┐    ┌──────────────────┐    ┌─────────────────┐
//! │   SOCKS5客户端   │───▶│  协议转换代理服务器  │───▶│   HTTP代理池     │
//! │                │    │                  │    │                │
//! │ 应用程序请求     │    │ SOCKS5 ←→ HTTP   │    │ 实际网络请求     │
//! └─────────────────┘    └──────────────────┘    └─────────────────┘
//! ```

pub mod config;
pub mod proxy;
pub mod server;
pub mod socks5;

// 重新导出主要类型，方便使用
pub use config::ProxyConfig;
pub use server::ProxyServer;
pub use socks5::{Address, AuthMethod, Command, ResponseCode, Socks5Handler};

/// 库版本信息
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 库名称
pub const NAME: &str = env!("CARGO_PKG_NAME");

/// 库描述
pub const DESCRIPTION: &str = env!("CARGO_PKG_DESCRIPTION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_info() {
        assert!(!VERSION.is_empty());
        assert!(!NAME.is_empty());
    }

    #[test]
    fn test_config_creation() {
        let config = ProxyConfig::default();
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_address_parsing() {
        use std::net::{Ipv4Addr, SocketAddr};
        
        // 测试IPv4地址
        let ipv4_addr = Address::IPv4(Ipv4Addr::new(127, 0, 0, 1), 8080);
        assert_eq!(ipv4_addr.to_string(), "127.0.0.1:8080");
        
        // 测试域名地址
        let domain_addr = Address::Domain("example.com".to_string(), 443);
        assert_eq!(domain_addr.to_string(), "example.com:443");
    }

    #[test]
    fn test_response_codes() {
        use crate::socks5::ResponseCode;
        
        assert_eq!(ResponseCode::Success as u8, 0x00);
        assert_eq!(ResponseCode::GeneralFailure as u8, 0x01);
        assert_eq!(ResponseCode::NetworkUnreachable as u8, 0x03);
        assert_eq!(ResponseCode::HostUnreachable as u8, 0x04);
        assert_eq!(ResponseCode::ConnectionRefused as u8, 0x05);
    }

    #[test]
    fn test_auth_methods() {
        use crate::socks5::AuthMethod;
        
        assert_eq!(AuthMethod::NoAuth as u8, 0x00);
        assert_eq!(AuthMethod::UserPass as u8, 0x02);
    }

    #[test]
    fn test_commands() {
        use crate::socks5::Command;
        
        assert_eq!(Command::Connect as u8, 0x01);
        assert_eq!(Command::Bind as u8, 0x02);
        assert_eq!(Command::UdpAssociate as u8, 0x03);
    }
}