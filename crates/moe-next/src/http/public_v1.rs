use super::{Reply, TypedResponse};
use crate::collector::{Statistic, View, millis};
use axum::{
    Extension, Router,
    extract::{Request, State},
    http::{
        HeaderName, HeaderValue, Method, StatusCode,
        header::{
            ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS,
            ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN, SERVER, VARY,
        },
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;
use uuid::Uuid;

const UNKNOWN: &str = "Unknown";

#[derive(Serialize, ToSchema)]
pub(super) struct Envelope<T> {
    code: i16,
    message: &'static str,
    data: T,
    #[schema(value_type = String, format = "uuid")]
    request_id: Uuid,
    ts: i64,
}
impl<T> Envelope<T> {
    fn ok(request_id: Uuid, data: T) -> Self {
        Self {
            code: 200,
            message: "ok",
            data,
            request_id,
            ts: millis(),
        }
    }
}
#[derive(Serialize)]
pub(super) struct Empty {}
impl utoipa::PartialSchema for Empty {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::Object)
            .additional_properties(Some(
                utoipa::openapi::schema::AdditionalProperties::FreeForm(false),
            ))
            .max_properties(Some(0))
            .into()
    }
}
impl utoipa::ToSchema for Empty {}
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Data {
    Ready(Arc<Statistic>),
    Missing(Empty),
}
impl utoipa::PartialSchema for Data {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::OneOfBuilder::new()
            .item(utoipa::openapi::Ref::from_schema_name(Statistic::name()))
            .item(utoipa::openapi::Ref::from_schema_name(Empty::name()))
            .into()
    }
}
impl utoipa::ToSchema for Data {
    fn name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("V1StatisticData")
    }
}
#[derive(Serialize)]
struct Info {
    donate: &'static str,
    copyright: &'static str,
    feedback: Feedback,
    build_info: Build,
}
#[derive(Serialize)]
struct Feedback {
    tips: &'static str,
    email: [&'static str; 3],
    qq: Contact,
}
#[derive(Serialize)]
struct Contact {
    group: u32,
    person: u32,
}
#[derive(Serialize)]
struct Build {
    version: &'static str,
    commit_hash: &'static str,
    commit_time: &'static str,
    generated_by: &'static str,
    os: String,
    debug: bool,
}
async fn root(Extension(id): Extension<Uuid>) -> Reply<Envelope<Info>> {
    let info = Info {
        donate: "Love us? donate at https://hitokoto.cn/donate",
        copyright: "Moe, a lightweight hitokoto status merge tool, authored by MoeTeam. Built with love.",
        feedback: Feedback {
            tips: "if you find anything that not works as expected, you can contact us directly. Thanks.",
            email: ["i@loli.oneline", "i@freejishu.com", "i@a632079.me"],
            qq: Contact {
                group: 33542648,
                person: 442971704,
            },
        },
        build_info: Build {
            version: env!("CARGO_PKG_VERSION"),
            commit_hash: option_env!("GITHUB_SHA").unwrap_or(UNKNOWN),
            commit_time: UNKNOWN,
            generated_by: "rustc",
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            debug: cfg!(debug_assertions),
        },
    };
    Ok(TypedResponse::ok(Envelope::ok(id, info)))
}
async fn ping(Extension(id): Extension<Uuid>) -> Reply<Envelope<Empty>> {
    Ok(TypedResponse::ok(Envelope::ok(id, Empty {})))
}
#[utoipa::path(
    get,
    path = "/v1/statistic",
    operation_id = "getV1Statistic",
    tag = "public",
    responses(
        (status = 200, description = "Merged live public v1 statistics (code=200 when published, code=-1 with empty data when unavailable)", body = Envelope<Data>)
    )
)]
pub(super) async fn statistic(
    State(view): State<View>,
    Extension(id): Extension<Uuid>,
) -> Reply<Envelope<Data>> {
    let envelope = match view.read() {
        Some(data) => Envelope::ok(id, Data::Ready(data)),
        None => Envelope {
            code: -1,
            message: "The Status Data is not found. Please try again later.",
            data: Data::Missing(Empty {}),
            request_id: id,
            ts: millis(),
        },
    };
    Ok(TypedResponse::ok(envelope))
}
async fn cors(mut req: Request, next: Next) -> Response {
    let id = Uuid::new_v4();
    req.extensions_mut().insert(id);
    let preflight = req.method() == Method::OPTIONS;
    let mut response = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = response.headers_mut();
    let value = HeaderValue::from_static;
    if let Ok(request_id) = HeaderValue::from_str(&id.to_string()) {
        h.insert(HeaderName::from_static("x-request-id"), request_id);
    }
    h.insert(SERVER, value("Moe"));
    h.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value("*"));
    h.insert(ACCESS_CONTROL_ALLOW_CREDENTIALS, value("true"));
    if preflight {
        h.insert(
            VARY,
            value("Origin, Access-Control-Request-Method, Access-Control-Request-Headers"),
        );
        h.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            value("GET,POST,PUT,PATCH,DELETE,HEAD,OPTIONS"),
        );
        h.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            value("Origin,Content-Length,Content-Type,Accept,Cookie"),
        );
    } else {
        h.insert(VARY, value("Origin"));
    }
    response
}
pub(super) fn routes(view: View) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/v1/ping", get(ping))
        .route("/v1/statistic", get(statistic))
        .route_layer(middleware::from_fn(cors))
        .with_state(view)
}
