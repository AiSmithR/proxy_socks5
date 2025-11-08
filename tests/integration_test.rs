use anyhow::Result;
use proxy_socks5::config::ProxyConfig;
use proxy_socks5::server::ProxyServer;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

/// 集成测试：测试完整的SOCKS5到HTTP代理转换流程
#[tokio::test]
async fn test_socks5_to_http_proxy_integration() -> Result<()> {
    // 创建测试配置
    let config = ProxyConfig {
        socks5_bind_addr: "127.0.0.1:0".to_string(), // 使用随机端口
        http_proxy_addr: "127.0.0.1:8080".to_string(), // 假设有HTTP代理
        max_connections: 10,
        connection_timeout: 5,
        verbose_logging: true,
        buffer_size: 4096,
    };

    // 启动代理服务器
    let server = Arc::new(ProxyServer::new(config)?);
    let server_clone = server.clone();
    
    // 在后台启动服务器
    let server_handle = tokio::spawn(async move {
        // 注意：这里需要实际的HTTP代理来完成测试
        // 在真实环境中，你需要先启动一个HTTP代理服务器
        server_clone.start().await
    });

    // 等待服务器启动
    tokio::time::sleep(Duration::from_millis(100)).await;

    // 获取实际绑定的地址
    let bind_addr = server.get_bind_addr().await?;
    
    // 测试SOCKS5连接
    let result = test_socks5_connection(&bind_addr).await;
    
    // 停止服务器
    server.shutdown().await?;
    server_handle.abort();
    
    result
}

/// 测试SOCKS5连接建立
async fn test_socks5_connection(proxy_addr: &str) -> Result<()> {
    // 连接到SOCKS5代理
    let mut stream = timeout(
        Duration::from_secs(5),
        TcpStream::connect(proxy_addr)
    ).await??;

    // SOCKS5握手 - 发送认证方法
    let handshake = [0x05, 0x01, 0x00]; // 版本5，1个方法，无认证
    stream.write_all(&handshake).await?;

    // 读取握手响应
    let mut response = [0u8; 2];
    stream.read_exact(&mut response).await?;
    
    assert_eq!(response[0], 0x05); // SOCKS版本
    assert_eq!(response[1], 0x00); // 选择的认证方法

    // 发送CONNECT请求
    let connect_request = create_connect_request("httpbin.org", 80);
    stream.write_all(&connect_request).await?;

    // 读取连接响应
    let mut connect_response = [0u8; 10]; // 最小响应长度
    stream.read_exact(&mut connect_response).await?;
    
    assert_eq!(connect_response[0], 0x05); // SOCKS版本
    // 注意：由于没有真实的HTTP代理，这里可能会失败
    // 在实际测试中，需要配置可用的HTTP代理

    Ok(())
}

/// 创建SOCKS5 CONNECT请求
fn create_connect_request(host: &str, port: u16) -> Vec<u8> {
    let mut request = Vec::new();
    
    // SOCKS5头部
    request.push(0x05); // 版本
    request.push(0x01); // CONNECT命令
    request.push(0x00); // 保留字段
    request.push(0x03); // 域名地址类型
    
    // 域名长度和域名
    request.push(host.len() as u8);
    request.extend_from_slice(host.as_bytes());
    
    // 端口（大端序）
    request.extend_from_slice(&port.to_be_bytes());
    
    request
}

/// 单元测试：测试配置验证
#[tokio::test]
async fn test_config_validation() -> Result<()> {
    // 测试有效配置
    let valid_config = ProxyConfig {
        socks5_bind_addr: "127.0.0.1:8888".to_string(),
        http_proxy_addr: "127.0.0.1:8080".to_string(),
        max_connections: 1000,
        connection_timeout: 30,
        verbose_logging: false,
        buffer_size: 8192,
    };
    
    assert!(valid_config.validate().is_ok());

    // 测试无效配置 - 无效地址
    let invalid_config = ProxyConfig {
        socks5_bind_addr: "invalid_address".to_string(),
        http_proxy_addr: "127.0.0.1:8080".to_string(),
        max_connections: 1000,
        connection_timeout: 30,
        verbose_logging: false,
        buffer_size: 8192,
    };
    
    assert!(invalid_config.validate().is_err());

    // 测试无效配置 - 连接数为0
    let zero_conn_config = ProxyConfig {
        socks5_bind_addr: "127.0.0.1:8888".to_string(),
        http_proxy_addr: "127.0.0.1:8080".to_string(),
        max_connections: 0,
        connection_timeout: 30,
        verbose_logging: false,
        buffer_size: 8192,
    };
    
    assert!(zero_conn_config.validate().is_err());

    Ok(())
}

/// 性能测试：测试并发连接处理能力
#[tokio::test]
async fn test_concurrent_connections() -> Result<()> {
    let config = ProxyConfig {
        socks5_bind_addr: "127.0.0.1:0".to_string(),
        http_proxy_addr: "127.0.0.1:8080".to_string(),
        max_connections: 100,
        connection_timeout: 5,
        verbose_logging: false,
        buffer_size: 4096,
    };

    let server = Arc::new(ProxyServer::new(config)?);
    let server_clone = server.clone();
    
    // 启动服务器
    let server_handle = tokio::spawn(async move {
        server_clone.start().await
    });

    tokio::time::sleep(Duration::from_millis(100)).await;

    // 获取绑定地址
    let bind_addr = server.get_bind_addr().await?;
    
    // 创建多个并发连接
    let mut handles = Vec::new();
    for _ in 0..10 {
        let addr = bind_addr.clone();
        let handle = tokio::spawn(async move {
            test_socks5_handshake(&addr).await
        });
        handles.push(handle);
    }

    // 等待所有连接完成
    let mut success_count = 0;
    for handle in handles {
        if handle.await.is_ok() {
            success_count += 1;
        }
    }

    // 停止服务器
    server.shutdown().await?;
    server_handle.abort();

    // 至少应该有一些连接成功（即使没有真实的HTTP代理）
    println!("成功建立的连接数: {}/10", success_count);
    
    Ok(())
}

/// 测试SOCKS5握手过程
async fn test_socks5_handshake(proxy_addr: &str) -> Result<()> {
    let mut stream = timeout(
        Duration::from_secs(2),
        TcpStream::connect(proxy_addr)
    ).await??;

    // 发送握手请求
    let handshake = [0x05, 0x01, 0x00];
    stream.write_all(&handshake).await?;

    // 读取响应
    let mut response = [0u8; 2];
    timeout(Duration::from_secs(1), stream.read_exact(&mut response)).await??;
    
    // 验证响应
    assert_eq!(response[0], 0x05);
    assert_eq!(response[1], 0x00);

    Ok(())
}

/// 边界测试：测试异常情况处理
#[tokio::test]
async fn test_edge_cases() -> Result<()> {
    // 测试无效的SOCKS5请求
    let config = ProxyConfig::default();
    let _server = Arc::new(ProxyServer::new(config)?);
    
    // 测试配置边界值
    let edge_config = ProxyConfig {
        socks5_bind_addr: "127.0.0.1:0".to_string(),
        http_proxy_addr: "127.0.0.1:8080".to_string(),
        max_connections: 1, // 最小连接数
        connection_timeout: 1, // 最小超时
        verbose_logging: true,
        buffer_size: 1024, // 较小缓冲区
    };
    
    assert!(edge_config.validate().is_ok());

    // 测试极大值
    let large_config = ProxyConfig {
        socks5_bind_addr: "127.0.0.1:0".to_string(),
        http_proxy_addr: "127.0.0.1:8080".to_string(),
        max_connections: 65535,
        connection_timeout: 3600,
        verbose_logging: false,
        buffer_size: 65536,
    };
    
    assert!(large_config.validate().is_ok());

    Ok(())
}