use crate::registry::{Error, model::Revision};
use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;
pub type HttpError = Error;
pub type Reply<T> = Result<TypedResponse<T>, HttpError>;

pub struct TypedResponse<T> {
    body: T,
    status: StatusCode,
    revision: Option<Revision>,
}
impl<T> TypedResponse<T> {
    pub fn ok(body: T) -> Self {
        Self {
            body,
            status: StatusCode::OK,
            revision: None,
        }
    }
    pub fn status(mut self, s: StatusCode) -> Self {
        self.status = s;
        self
    }
    pub fn etag(mut self, r: Revision) -> Self {
        self.revision = Some(r);
        self
    }
}
impl<T: Serialize> IntoResponse for TypedResponse<T> {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(self.body)).into_response();
        if let Some(r) = self.revision
            && let Ok(tag) = HeaderValue::from_str(&format!("\"{}\"", r.0))
        {
            response.headers_mut().insert(header::ETAG, tag);
        }
        response
    }
}
#[derive(Serialize, ToSchema)]
pub(crate) struct Failure {
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<Revision>,
}
impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Busy => StatusCode::TOO_MANY_REQUESTS,
            Self::Invalid => StatusCode::BAD_REQUEST,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::Missing => StatusCode::NOT_FOUND,
            Self::Conflict => StatusCode::CONFLICT,
            Self::Stale { .. } => StatusCode::PRECONDITION_FAILED,
            Self::Precondition => StatusCode::PRECONDITION_REQUIRED,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        };
        let revision = if let Self::Stale { current } = self {
            Some(current)
        } else {
            None
        };
        TypedResponse::ok(Failure {
            code: self.code(),
            revision,
        })
        .status(status)
        .into_response()
    }
}
