use crate::config::ProxyConfig;
use crate::socks5::{Address, ResponseCode, Socks5Handler};
use anyhow::{anyhow, Result};
use std::net::SocketAddr;
use tokio::io::{copy_bidirectional, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Duration};

/// HTTP 代理连接器
pub struct HttpProxyConnector {
    proxy_addr: String,
    timeout: Duration,
}

impl HttpProxyConnector {
    /// 创建新的HTTP代理连接器
    pub fn new(proxy_addr: String, timeout_secs: u64) -> Self {
        Self { 
            proxy_addr,
            timeout: Duration::from_secs(timeout_secs),
        }
    }
    
    /// 通过 HTTP 代理建立到目标地址的连接
    pub async fn connect(&self, target_addr: &Address) -> Result<TcpStream> {
        log::debug!("通过HTTP代理连接到: {}", target_addr.to_string());
        
        // 连接到 HTTP 代理服务器
        let mut proxy_stream = timeout(self.timeout, TcpStream::connect(&self.proxy_addr))
            .await
            .map_err(|_| anyhow!("连接HTTP代理超时"))?
            .map_err(|e| anyhow!("连接HTTP代理失败: {}", e))?;
        
        // 构建 HTTP CONNECT 请求
        let connect_request = format!(
            "CONNECT {} HTTP/1.1\r\nHost: {}\r\nProxy-Connection: keep-alive\r\n\r\n",
            target_addr.to_string(),
            target_addr.host()
        );
        
        // 发送 CONNECT 请求
        proxy_stream.write_all(connect_request.as_bytes()).await?;
        
        // 读取 HTTP 响应
        let mut response_buffer = Vec::new();
        let mut temp_buffer = [0u8; 1];
        let mut header_end_found = false;
        
        // 读取响应头直到找到 \r\n\r\n
        while !header_end_found {
            match timeout(self.timeout, proxy_stream.read_exact(&mut temp_buffer)).await {
                Ok(Ok(_)) => {
                    response_buffer.push(temp_buffer[0]);
                    
                    // 检查是否到达响应头结尾
                    if response_buffer.len() >= 4 {
                        let len = response_buffer.len();
                        if &response_buffer[len-4..len] == b"\r\n\r\n" {
                            header_end_found = true;
                        }
                    }
                    
                    // 防止响应头过长
                    if response_buffer.len() > 8192 {
                        return Err(anyhow!("HTTP代理响应头过长"));
                    }
                }
                Ok(Err(e)) => return Err(anyhow!("读取HTTP代理响应失败: {}", e)),
                Err(_) => return Err(anyhow!("读取HTTP代理响应超时")),
            }
        }
        
        // 解析 HTTP 响应状态
        let response_str = String::from_utf8_lossy(&response_buffer);
        log::debug!("HTTP代理响应: {}", response_str.trim());
        
        // 检查响应状态码
        if !response_str.starts_with("HTTP/1.1 200") && !response_str.starts_with("HTTP/1.0 200") {
            return Err(anyhow!("HTTP代理连接失败: {}", response_str.lines().next().unwrap_or("未知错误")));
        }
        
        log::info!("成功通过HTTP代理建立连接到: {}", target_addr.to_string());
        Ok(proxy_stream)
    }
}

/// SOCKS5 到 HTTP 代理转换器
pub struct ProxyConverter {
    config: ProxyConfig,
    http_connector: HttpProxyConnector,
}

impl ProxyConverter {
    /// 创建新的代理转换器
    pub fn new(config: ProxyConfig) -> Self {
        let http_connector = HttpProxyConnector::new(
            config.http_proxy_addr.clone(),
            config.connection_timeout,
        );
        
        Self {
            http_connector,
            config,
        }
    }
    
    /// 处理单个 SOCKS5 客户端连接
    pub async fn handle_client(&self, mut client_stream: TcpStream) -> Result<()> {
        let client_addr = client_stream.peer_addr()?;
        log::info!("接受新的SOCKS5连接: {}", client_addr);
        
        // 执行 SOCKS5 握手
        if let Err(e) = Socks5Handler::handshake(&mut client_stream).await {
            log::error!("SOCKS5握手失败 ({}): {}", client_addr, e);
            return Err(e);
        }
        
        // 解析 SOCKS5 请求
        let request = match Socks5Handler::parse_request(&mut client_stream).await {
            Ok(req) => req,
            Err(e) => {
                log::error!("解析SOCKS5请求失败 ({}): {}", client_addr, e);
                let _ = Socks5Handler::send_response(
                    &mut client_stream,
                    ResponseCode::GeneralFailure,
                    None,
                ).await;
                return Err(e);
            }
        };
        
        // 处理不同类型的 SOCKS5 命令
        match request.command {
            crate::socks5::Command::Connect => {
                self.handle_connect(client_stream, &request.address, client_addr).await
            }
            crate::socks5::Command::Bind => {
                log::warn!("BIND命令暂不支持 ({})", client_addr);
                let mut stream = client_stream;
                let _ = Socks5Handler::send_response(
                    &mut stream,
                    ResponseCode::CommandNotSupported,
                    None,
                ).await;
                Err(anyhow!("BIND命令暂不支持"))
            }
            crate::socks5::Command::UdpAssociate => {
                log::warn!("UDP ASSOCIATE命令暂不支持 ({})", client_addr);
                let mut stream = client_stream;
                let _ = Socks5Handler::send_response(
                    &mut stream,
                    ResponseCode::CommandNotSupported,
                    None,
                ).await;
                Err(anyhow!("UDP ASSOCIATE命令暂不支持"))
            }
        }
    }
    
    /// 处理 CONNECT 命令
    async fn handle_connect(
        &self,
        mut client_stream: TcpStream,
        target_addr: &Address,
        client_addr: SocketAddr,
    ) -> Result<()> {
        log::info!("处理CONNECT请求: {} -> {}", client_addr, target_addr.to_string());
        
        // 通过 HTTP 代理连接到目标地址
        let mut target_stream = match self.http_connector.connect(target_addr).await {
            Ok(stream) => stream,
            Err(e) => {
                log::error!("连接目标地址失败 ({} -> {}): {}", 
                    client_addr, target_addr.to_string(), e);
                
                // 根据错误类型选择合适的响应码
                let response_code = if e.to_string().contains("超时") {
                    ResponseCode::TtlExpired
                } else if e.to_string().contains("拒绝") {
                    ResponseCode::ConnectionRefused
                } else if e.to_string().contains("网络") {
                    ResponseCode::NetworkUnreachable
                } else {
                    ResponseCode::HostUnreachable
                };
                
                let _ = Socks5Handler::send_response(
                    &mut client_stream,
                    response_code,
                    None,
                ).await;
                return Err(e);
            }
        };
        
        // 发送成功响应
        if let Err(e) = Socks5Handler::send_response(
            &mut client_stream,
            ResponseCode::Success,
            self.config.socks5_bind_addr.parse().ok(),
        ).await {
            log::error!("发送SOCKS5响应失败 ({}): {}", client_addr, e);
            return Err(e);
        }
        
        log::info!("建立数据通道: {} <-> {}", client_addr, target_addr.to_string());
        
        // 开始双向数据转发
        match copy_bidirectional(&mut client_stream, &mut target_stream).await {
            Ok((client_to_target, target_to_client)) => {
                log::info!(
                    "连接关闭 ({}): 上传 {} 字节, 下载 {} 字节",
                    client_addr,
                    client_to_target,
                    target_to_client
                );
            }
            Err(e) => {
                log::warn!("数据转发错误 ({}): {}", client_addr, e);
            }
        }
        
        Ok(())
    }
}