use crate::Hash;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("chunk {0} not found")]
    NotFound(Hash),
    #[error("chunk {0} failed verification")]
    Corrupt(Hash),
    #[error("decode: {0}")]
    Decode(#[from] postcard::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("store: {0}")]
    Store(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
