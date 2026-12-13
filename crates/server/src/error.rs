use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use gamelog_shared::ErrorBody;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("{0}")]
    Invalid(String),
    #[error("missing or wrong API token")]
    Unauthorized,
    #[error("{0} is not configured on the server")]
    NotConfigured(&'static str),
    #[error("{provider} request failed: {message}")]
    Upstream {
        provider: &'static str,
        message: String,
    },
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl Error {
    pub fn upstream(provider: &'static str, message: impl Into<String>) -> Self {
        Self::Upstream {
            provider,
            message: message.into(),
        }
    }

    /// Wraps a transport error. The URL is dropped because some providers take the
    /// credential as a query parameter.
    pub fn http(provider: &'static str, error: reqwest::Error) -> Self {
        Self::upstream(provider, error.without_url().to_string())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::NotConfigured(_) => StatusCode::CONFLICT,
            Self::Upstream { .. } => StatusCode::BAD_GATEWAY,
            Self::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        match &self {
            Self::Database(source) => tracing::error!(error = %source, "database error"),
            Self::Upstream { .. } => tracing::warn!(error = %self, "upstream error"),
            _ => {}
        }
        let body = ErrorBody {
            error: self.to_string(),
        };
        (status, Json(body)).into_response()
    }
}
