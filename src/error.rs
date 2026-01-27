#[derive(thiserror::Error, Debug)]
pub enum LatError {
    #[error("invalid line range '{0}': {1}")]
    InvalidRange(String, String),

    #[error("invalid template: {0}")]
    InvalidTemplate(String),
}
