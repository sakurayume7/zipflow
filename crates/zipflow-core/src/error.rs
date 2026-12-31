use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("不支持的压缩包格式: {0}")]
    UnsupportedFormat(String),

    #[error("文件不存在: {0}")]
    NotFound(String),

    #[error("安全限制: {0}")]
    Security(String),

    #[error("压缩包已加密，暂不支持密码访问")]
    Encrypted,

    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("ZIP 错误: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("7z 错误: {0}")]
    SevenZip(#[from] sevenz_rust2::Error),

    #[error("图片解码错误: {0}")]
    Image(#[from] image::ImageError),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;
