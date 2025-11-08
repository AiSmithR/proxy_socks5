use anyhow::{anyhow, Result};
use bytes::{BufMut, BytesMut};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// SOCKS5 版本号
const SOCKS5_VERSION: u8 = 0x05;

/// SOCKS5 认证方法
#[derive(Debug, Clone, Copy)]
pub enum AuthMethod {
    NoAuth = 0x00,
    UserPass = 0x02,
    NoAcceptable = 0xFF,
}

/// SOCKS5 命令类型
#[derive(Debug, Clone, Copy)]
pub enum Command {
    Connect = 0x01,
    Bind = 0x02,
    UdpAssociate = 0x03,
}

/// SOCKS5 地址类型
#[derive(Debug, Clone)]
pub enum Address {
    IPv4(Ipv4Addr, u16),
    IPv6(Ipv6Addr, u16),
    Domain(String, u16),
}

/// SOCKS5 请求结构
#[derive(Debug, Clone)]
pub struct Socks5Request {
    pub command: Command,
    pub address: Address,
}

/// SOCKS5 响应状态码
#[derive(Debug, Clone, Copy)]
pub enum ResponseCode {
    Success = 0x00,
    GeneralFailure = 0x01,
    ConnectionNotAllowed = 0x02,
    NetworkUnreachable = 0x03,
    HostUnreachable = 0x04,
    ConnectionRefused = 0x05,
    TtlExpired = 0x06,
    CommandNotSupported = 0x07,
    AddressTypeNotSupported = 0x08,
}

impl Address {
    /// 将地址转换为字符串格式
    pub fn to_string(&self) -> String {
        match self {
            Address::IPv4(ip, port) => format!("{}:{}", ip, port),
            Address::IPv6(ip, port) => format!("[{}]:{}", ip, port),
            Address::Domain(domain, port) => format!("{}:{}", domain, port),
        }
    }
    
    /// 获取端口号
    pub fn port(&self) -> u16 {
        match self {
            Address::IPv4(_, port) | Address::IPv6(_, port) | Address::Domain(_, port) => *port,
        }
    }
    
    /// 获取主机地址
    pub fn host(&self) -> String {
        match self {
            Address::IPv4(ip, _) => ip.to_string(),
            Address::IPv6(ip, _) => ip.to_string(),
            Address::Domain(domain, _) => domain.clone(),
        }
    }
}

/// SOCKS5 协议处理器
pub struct Socks5Handler;

impl Socks5Handler {
    /// 处理 SOCKS5 握手过程
    pub async fn handshake(stream: &mut TcpStream) -> Result<()> {
        // 读取客户端认证方法请求
        let mut buf = [0u8; 257]; // 最大可能的握手请求大小
        let n = stream.read(&mut buf).await?;
        
        if n < 3 {
            return Err(anyhow!("SOCKS5握手请求过短"));
        }
        
        // 验证版本号
        if buf[0] != SOCKS5_VERSION {
            return Err(anyhow!("不支持的SOCKS版本: {}", buf[0]));
        }
        
        let method_count = buf[1] as usize;
        if n < 2 + method_count {
            return Err(anyhow!("SOCKS5握手请求数据不完整"));
        }
        
        // 检查支持的认证方法
        let methods = &buf[2..2 + method_count];
        let selected_method = if methods.contains(&(AuthMethod::NoAuth as u8)) {
            AuthMethod::NoAuth
        } else {
            AuthMethod::NoAcceptable
        };
        
        // 发送认证方法选择响应
        let response = [SOCKS5_VERSION, selected_method as u8];
        stream.write_all(&response).await?;
        
        if matches!(selected_method, AuthMethod::NoAcceptable) {
            return Err(anyhow!("没有可接受的认证方法"));
        }
        
        log::debug!("SOCKS5握手完成，选择认证方法: {:?}", selected_method);
        Ok(())
    }
    
    /// 解析 SOCKS5 连接请求
    pub async fn parse_request(stream: &mut TcpStream) -> Result<Socks5Request> {
        let mut buf = [0u8; 4];
        stream.read_exact(&mut buf).await?;
        
        // 验证版本号
        if buf[0] != SOCKS5_VERSION {
            return Err(anyhow!("不支持的SOCKS版本: {}", buf[0]));
        }
        
        // 解析命令
        let command = match buf[1] {
            0x01 => Command::Connect,
            0x02 => Command::Bind,
            0x03 => Command::UdpAssociate,
            cmd => return Err(anyhow!("不支持的SOCKS5命令: {}", cmd)),
        };
        
        // buf[2] 是保留字段，应该为0
        if buf[2] != 0x00 {
            return Err(anyhow!("SOCKS5请求格式错误"));
        }
        
        // 解析地址类型和地址
        let address_type = buf[3];
        let address = match address_type {
            0x01 => {
                // IPv4 地址
                let mut addr_buf = [0u8; 6]; // 4字节IP + 2字节端口
                stream.read_exact(&mut addr_buf).await?;
                let ip = Ipv4Addr::new(addr_buf[0], addr_buf[1], addr_buf[2], addr_buf[3]);
                let port = u16::from_be_bytes([addr_buf[4], addr_buf[5]]);
                Address::IPv4(ip, port)
            }
            0x03 => {
                // 域名地址
                let mut len_buf = [0u8; 1];
                stream.read_exact(&mut len_buf).await?;
                let domain_len = len_buf[0] as usize;
                
                let mut domain_buf = vec![0u8; domain_len + 2]; // 域名 + 2字节端口
                stream.read_exact(&mut domain_buf).await?;
                
                let domain = String::from_utf8(domain_buf[..domain_len].to_vec())
                    .map_err(|_| anyhow!("无效的域名编码"))?;
                let port = u16::from_be_bytes([
                    domain_buf[domain_len],
                    domain_buf[domain_len + 1],
                ]);
                Address::Domain(domain, port)
            }
            0x04 => {
                // IPv6 地址
                let mut addr_buf = [0u8; 18]; // 16字节IP + 2字节端口
                stream.read_exact(&mut addr_buf).await?;
                let ip = Ipv6Addr::from([
                    addr_buf[0], addr_buf[1], addr_buf[2], addr_buf[3],
                    addr_buf[4], addr_buf[5], addr_buf[6], addr_buf[7],
                    addr_buf[8], addr_buf[9], addr_buf[10], addr_buf[11],
                    addr_buf[12], addr_buf[13], addr_buf[14], addr_buf[15],
                ]);
                let port = u16::from_be_bytes([addr_buf[16], addr_buf[17]]);
                Address::IPv6(ip, port)
            }
            _ => return Err(anyhow!("不支持的地址类型: {}", address_type)),
        };
        
        log::debug!("解析SOCKS5请求: {:?} -> {}", command, address.to_string());
        
        Ok(Socks5Request { command, address })
    }
    
    /// 发送 SOCKS5 响应
    pub async fn send_response(
        stream: &mut TcpStream,
        code: ResponseCode,
        bind_addr: Option<SocketAddr>,
    ) -> Result<()> {
        let mut response = BytesMut::with_capacity(22); // 最大响应大小
        
        // 版本号和响应码
        response.put_u8(SOCKS5_VERSION);
        response.put_u8(code as u8);
        response.put_u8(0x00); // 保留字段
        
        // 绑定地址信息
        match bind_addr {
            Some(SocketAddr::V4(addr)) => {
                response.put_u8(0x01); // IPv4
                response.put_slice(&addr.ip().octets());
                response.put_u16(addr.port());
            }
            Some(SocketAddr::V6(addr)) => {
                response.put_u8(0x04); // IPv6
                response.put_slice(&addr.ip().octets());
                response.put_u16(addr.port());
            }
            None => {
                // 使用默认的空地址
                response.put_u8(0x01); // IPv4
                response.put_u32(0); // 0.0.0.0
                response.put_u16(0); // 端口0
            }
        }
        
        stream.write_all(&response).await?;
        
        log::debug!("发送SOCKS5响应: {:?}", code);
        Ok(())
    }
}