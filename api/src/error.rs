//! ข้อผิดพลาดของ API — ตอบเป็น JSON {"error": "..."} เหมือนระบบเดิม
use axum::{http::StatusCode, response::{IntoResponse, Response}, Json};
use serde_json::json;

#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub msg: String,
}
pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(status: StatusCode, msg: impl Into<String>) -> Self {
        AppError { status, msg: msg.into() }
    }
    /// 400 — ข้อมูลที่ส่งมาไม่ผ่านกฎ
    pub fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "กรุณาเข้าสู่ระบบ")
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, msg)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.msg }))).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("db: {e}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "ข้อผิดพลาดภายในระบบ")
    }
}
impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        tracing::error!("io: {e}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "ข้อผิดพลาดภายในระบบ")
    }
}
impl From<crate::otcalc::CalcError> for AppError {
    fn from(e: crate::otcalc::CalcError) -> Self {
        Self::bad(e.to_string())
    }
}
