use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use sb_core::{
    CoreError, CreateFromTemplateInput, CreateNoteInput, DailyNoteInput, ImportConflictPolicy,
    MoveNoteInput, QuickCaptureInput, RemoteInspector, SearchQuery, UpdateNoteInput, Vault,
};
use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

const INDEX_HTML: &str = include_str!("assets/index.html");
const STYLE_CSS: &str = include_str!("assets/style.css");
const APP_JS: &str = include_str!("assets/app.js");

pub type UrlOpenCallback = Arc<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct AppState {
    pub vault: Vault,
    pub remote: RemoteInspector,
    pub open_in_app_handler: Option<UrlOpenCallback>,
    pub open_external_handler: Option<UrlOpenCallback>,
}

impl AppState {
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            remote: RemoteInspector::new(),
            open_in_app_handler: None,
            open_external_handler: None,
        }
    }

    pub fn with_in_app_handler(mut self, handler: UrlOpenCallback) -> Self {
        self.open_in_app_handler = Some(handler);
        self
    }

    pub fn with_external_handler(mut self, handler: UrlOpenCallback) -> Self {
        self.open_external_handler = Some(handler);
        self
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/assets/style.css", get(serve_css))
        .route("/assets/app.js", get(serve_js))
        .route("/api/health", get(health))
        .route("/api/overview", get(overview))
        .route("/api/notes", get(list_notes).post(create_note))
        .route("/api/notes/from-template", post(create_from_template))
        .route(
            "/api/notes/{id}",
            get(get_note).put(update_note).delete(delete_note),
        )
        .route("/api/notes/{id}/move", post(move_note))
        .route("/api/markdown/render", post(render_draft_markdown))
        .route("/api/daily", post(open_daily_note))
        .route("/api/templates", get(list_templates))
        .route("/api/capture", post(quick_capture))
        .route("/api/graph", get(knowledge_graph))
        .route("/api/folders", post(create_folder).delete(delete_folder))
        .route("/api/folders/move", post(move_folder))
        .route("/api/search", get(search_notes))
        .route("/api/reindex", post(reindex_vault))
        .route("/api/export/zip", get(export_zip))
        .route(
            "/api/import/zip",
            post(import_zip).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/api/remote/inspect", post(remote_inspect))
        .route("/api/remote/snapshot", post(remote_snapshot))
        .route("/api/remote/snapshots", get(list_snapshots))
        .route(
            "/api/remote/snapshots/{filename}",
            get(read_snapshot).delete(delete_snapshot),
        )
        .route("/api/remote/open-external", post(remote_open_external))
        .route("/api/remote/open-app", post(remote_open_app))
        .with_state(state)
}

#[derive(Debug)]
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "error": self.1 });
        (self.0, Json(body)).into_response()
    }
}

impl From<CoreError> for ApiError {
    fn from(err: CoreError) -> Self {
        let status = match &err {
            CoreError::NoteNotFound(_) | CoreError::FolderNotFound(_) => StatusCode::NOT_FOUND,
            CoreError::AlreadyExists(_) => StatusCode::CONFLICT,
            CoreError::InvalidPath(_) | CoreError::Validation(_) | CoreError::Yaml(_) => {
                StatusCode::BAD_REQUEST
            }
            CoreError::Remote(_) => StatusCode::BAD_GATEWAY,
            CoreError::Io(_) | CoreError::Database(_) | CoreError::Json(_) | CoreError::Zip(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        ApiError(status, err.to_string())
    }
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn serve_css() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/css; charset=utf-8"),
        )],
        STYLE_CSS,
    )
}

async fn serve_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/javascript; charset=utf-8"),
        )],
        APP_JS,
    )
}

async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "native_in_app_window": state.open_in_app_handler.is_some(),
    }))
}

async fn overview(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let ov = state.vault.overview()?;
    Ok(Json(ov))
}

#[derive(Debug, Deserialize)]
struct ListNotesParams {
    folder: Option<String>,
    tag: Option<String>,
}

async fn list_notes(
    State(state): State<AppState>,
    Query(params): Query<ListNotesParams>,
) -> Result<impl IntoResponse, ApiError> {
    let notes = state
        .vault
        .list_notes(params.folder.as_deref(), params.tag.as_deref())?;
    Ok(Json(notes))
}

async fn create_note(
    State(state): State<AppState>,
    Json(input): Json<CreateNoteInput>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = state.vault.create_note(input)?;
    Ok((StatusCode::CREATED, Json(detail)))
}

async fn get_note(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = state.vault.get_note(id)?;
    Ok(Json(detail))
}

async fn update_note(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateNoteInput>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = state.vault.update_note(id, input)?;
    Ok(Json(detail))
}

async fn move_note(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<MoveNoteInput>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = state.vault.move_note(id, input)?;
    Ok(Json(detail))
}

async fn delete_note(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    state.vault.delete_note(id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct CreateFolderPayload {
    path: String,
}

async fn create_folder(
    State(state): State<AppState>,
    Json(payload): Json<CreateFolderPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let created = state.vault.create_folder(&payload.path)?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "path": created })),
    ))
}

#[derive(Debug, Deserialize)]
struct MoveFolderPayload {
    source_path: String,
    target_path: String,
}

async fn move_folder(
    State(state): State<AppState>,
    Json(payload): Json<MoveFolderPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let moved = state
        .vault
        .move_folder(&payload.source_path, &payload.target_path)?;
    Ok(Json(serde_json::json!({ "path": moved })))
}

#[derive(Debug, Deserialize)]
struct DeleteFolderPayload {
    path: String,
    #[serde(default)]
    recursive: bool,
}

async fn delete_folder(
    State(state): State<AppState>,
    Json(payload): Json<DeleteFolderPayload>,
) -> Result<impl IntoResponse, ApiError> {
    state.vault.delete_folder(&payload.path, payload.recursive)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    folder: Option<String>,
    tag: Option<String>,
    #[serde(default)]
    limit: usize,
}

async fn search_notes(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Result<impl IntoResponse, ApiError> {
    let hits = state.vault.search(&SearchQuery {
        query: params.q,
        folder: params.folder,
        tag: params.tag,
        limit: params.limit,
    })?;
    Ok(Json(hits))
}

async fn reindex_vault(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let count = state.vault.reindex()?;
    Ok(Json(serde_json::json!({ "reindexed_notes": count })))
}

async fn export_zip(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let bytes = state.vault.export_zip_bytes()?;
    let headers = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/zip"),
        ),
        (
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=\"second-brain-export.zip\""),
        ),
    ];
    Ok((headers, bytes))
}

#[derive(Debug, Deserialize)]
struct ImportParams {
    #[serde(default)]
    policy: ImportConflictPolicy,
}

async fn import_zip(
    State(state): State<AppState>,
    Query(params): Query<ImportParams>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let summary = state.vault.import_zip_bytes(&body, params.policy)?;
    Ok(Json(summary))
}

#[derive(Debug, Deserialize)]
struct RemoteUrlPayload {
    url: String,
}

async fn remote_inspect(
    State(state): State<AppState>,
    Json(payload): Json<RemoteUrlPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let preview = state.remote.inspect_url(&payload.url).await;
    Ok(Json(preview))
}

#[derive(Debug, Serialize)]
struct SnapshotResponse {
    saved_path: String,
}

async fn remote_snapshot(
    State(state): State<AppState>,
    Json(payload): Json<RemoteUrlPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let html = state.remote.fetch_snapshot_html(&payload.url).await?;
    let path = state.vault.save_remote_snapshot(&payload.url, &html)?;
    Ok(Json(SnapshotResponse {
        saved_path: path.display().to_string(),
    }))
}

async fn list_snapshots(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let items = state.vault.list_snapshots()?;
    Ok(Json(items))
}

async fn read_snapshot(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let html = state.vault.read_snapshot(&filename)?;
    // Serve saved snapshots in a strict sandbox CSP so untrusted scripts cannot run
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data: http: https:;"),
            ),
        ],
        html,
    ))
}

async fn delete_snapshot(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    state.vault.delete_snapshot(&filename)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct RenderDraftPayload {
    #[serde(default)]
    folder_path: String,
    body: String,
}

async fn render_draft_markdown(
    State(state): State<AppState>,
    Json(payload): Json<RenderDraftPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let rendered = state
        .vault
        .render_draft_preview(&payload.folder_path, &payload.body)?;
    Ok(Json(rendered))
}

async fn open_daily_note(
    State(state): State<AppState>,
    payload: Option<Json<DailyNoteInput>>,
) -> Result<impl IntoResponse, ApiError> {
    let input = payload.map(|Json(v)| v).unwrap_or_default();
    let detail = state.vault.open_or_create_daily_note(input)?;
    Ok(Json(detail))
}

async fn list_templates(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let items = state.vault.list_templates()?;
    Ok(Json(items))
}

async fn create_from_template(
    State(state): State<AppState>,
    Json(input): Json<CreateFromTemplateInput>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = state.vault.create_note_from_template(input)?;
    Ok((StatusCode::CREATED, Json(detail)))
}

async fn quick_capture(
    State(state): State<AppState>,
    Json(input): Json<QuickCaptureInput>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = state.vault.quick_capture(input)?;
    Ok(Json(detail))
}

#[derive(Debug, Deserialize)]
struct GraphParams {
    folder: Option<String>,
    tag: Option<String>,
}

async fn knowledge_graph(
    State(state): State<AppState>,
    Query(params): Query<GraphParams>,
) -> Result<impl IntoResponse, ApiError> {
    let graph = state
        .vault
        .knowledge_graph(params.folder.as_deref(), params.tag.as_deref())?;
    Ok(Json(graph))
}

async fn remote_open_external(
    State(state): State<AppState>,
    Json(payload): Json<RemoteUrlPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let clean = validate_http_or_https(&payload.url)?;
    if let Some(handler) = &state.open_external_handler {
        handler(clean.as_str())
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    } else {
        open::that(clean.as_str())
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to open system browser: {e}")))?;
    }
    Ok(Json(serde_json::json!({ "opened": true, "url": clean.as_str() })))
}

async fn remote_open_app(
    State(state): State<AppState>,
    Json(payload): Json<RemoteUrlPayload>,
) -> Result<impl IntoResponse, ApiError> {
    let clean = validate_http_or_https(&payload.url)?;
    if let Some(handler) = &state.open_in_app_handler {
        handler(clean.as_str())
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Ok(Json(serde_json::json!({
            "opened_in_app": true,
            "url": clean.as_str()
        })));
    }
    Ok(Json(serde_json::json!({
        "opened_in_app": false,
        "fallback_system_browser": true,
        "url": clean.as_str()
    })))
}

fn validate_http_or_https(raw: &str) -> Result<Url, ApiError> {
    let parsed = Url::parse(raw.trim())
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("Invalid URL: {e}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Only http and https URLs can be opened".to_string(),
        ));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use sb_core::NoteDetail;
    use std::sync::Mutex;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn api_crud_move_search_backlinks_export_and_external_open() {
        let dir = tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let opened_urls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let opened_clone = opened_urls.clone();

        let state = AppState::new(vault).with_external_handler(Arc::new(move |url| {
            opened_clone.lock().unwrap().push(url.to_string());
            Ok(())
        }));
        let app = build_router(state);

        // 1. Create folder
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/folders")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"path":"work/2026"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);

        // 2. Create target note
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/notes")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"title":"Roadmap","folder_path":"work/2026","tags":["strategy"],"body":"Q1 milestones"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let target: NoteDetail = serde_json::from_slice(&bytes).unwrap();

        // 3. Create linking note with schedule link
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/notes")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"title":"Standup","folder_path":"","tags":["daily"],"body":"See [[Roadmap]] and [Team Calendar](https://cal.example.org/team)"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);

        // 4. Verify backlinks on Roadmap
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/notes/{}", target.note.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let target_loaded: NoteDetail = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(target_loaded.backlinks.len(), 1);

        // 5. Move Roadmap to archive
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/notes/{}/move", target.note.id))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"target_folder":"archive"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // 6. Search by folder name & tag
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/search?q=archive")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let hits: Vec<sb_core::SearchHit> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, target.note.id);

        // 7. Export ZIP
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/export/zip")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let zip_bytes = res.into_body().collect().await.unwrap().to_bytes();
        assert!(!zip_bytes.is_empty());

        // 8. Open external URL safely & reject javascript: scheme
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/remote/open-external")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"url":"https://cal.example.org/team"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(opened_urls.lock().unwrap().len(), 1);

        let bad_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/remote/open-external")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"url":"javascript:alert(1)"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn api_draft_render_daily_templates_capture_graph_folder_move_and_snapshots() {
        let dir = tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault
            .save_remote_snapshot("https://example.com", "<html><body>Hi</body></html>")
            .unwrap();

        let opened_app: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let opened_clone = opened_app.clone();
        let state = AppState::new(vault).with_in_app_handler(Arc::new(move |url| {
            opened_clone.lock().unwrap().push(url.to_string());
            Ok(())
        }));
        let app = build_router(state);

        // Templates + Daily + Capture + Graph
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/notes")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"title":"Project Alpha","folder_path":"work/active","tags":["alpha"],"body":"Core spec"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);

        // Move folder via API
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/folders/move")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"source_path":"work/active","target_path":"work/shipped"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // Quick capture linking to Project Alpha
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/capture")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"text":"Follow up [[Project Alpha]]","target":"daily"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // Draft markdown render
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/markdown/render")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"folder_path":"","body":"Check [[Project Alpha]]"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let draft: sb_core::DraftRenderResult =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(draft.outgoing_links.len(), 1);
        assert!(draft.outgoing_links[0].resolved_note_id.is_some());

        // Knowledge graph
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/graph")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let graph: sb_core::KnowledgeGraph =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert!(!graph.edges.is_empty());

        // Snapshots list, read (with CSP sandbox), delete
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/remote/snapshots")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let snaps: Vec<sb_core::SnapshotEntry> =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(snaps.len(), 1);

        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/remote/snapshots/{}", snaps[0].filename))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.headers().contains_key(header::CONTENT_SECURITY_POLICY));

        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/remote/snapshots/{}", snaps[0].filename))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        // Open-app desktop handler
        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/remote/open-app")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"url":"https://cal.example.org/team"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(opened_app.lock().unwrap().len(), 1);
    }
}
