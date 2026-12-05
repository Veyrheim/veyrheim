//! Integration tests for `veyrheim-mercure`: real HTTP Mercure hub publishing (HS256 JWT +
//! form-encoded topics/JSON-LD payloads) and `MercureProcessorDecorator` create/update/delete.

use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::Deserialize;
use serde_json::Value;
use tokio::net::TcpListener;
use veyrheim_core::{ApiError, ApiResource, ItemContext, ItemProvider, ProcessContext, Processor};
use veyrheim_macros::ApiResource;
use veyrheim_mercure::{
    HttpMercurePublisher, InMemoryMercurePublisher, MercureOptions, MercureProcessorDecorator,
};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "ChatMessage",
    path = "/messages",
    mercure,
    operations(
        get(provider = DummyProvider),
        post(processor = EchoProcessor),
        delete(provider = DummyProvider, processor = DeleteProcessor),
    ),
)]
struct ChatMessage {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    body: String,
}

struct DummyProvider;
impl ItemProvider<ChatMessage> for DummyProvider {
    fn provide(
        &self,
        _ctx: &ItemContext<ChatMessage>,
    ) -> impl Future<Output = Result<Option<ChatMessage>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

struct EchoProcessor;
impl Processor<ChatMessage> for EchoProcessor {
    fn process(
        &self,
        mut msg: ChatMessage,
        _ctx: &ProcessContext<ChatMessage>,
    ) -> impl Future<Output = Result<Option<ChatMessage>, ApiError>> + Send {
        if msg.id == 0 {
            msg.id = 7;
        }
        std::future::ready(Ok(Some(msg)))
    }
}

struct DeleteProcessor;
impl Processor<ChatMessage> for DeleteProcessor {
    fn process(
        &self,
        _msg: ChatMessage,
        _ctx: &ProcessContext<ChatMessage>,
    ) -> impl Future<Output = Result<Option<ChatMessage>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

#[derive(Debug, Deserialize)]
struct HubClaims {
    mercure: HubMercureClaim,
}

#[derive(Debug, Deserialize)]
struct HubMercureClaim {
    publish: Vec<String>,
}

#[derive(Clone, Debug)]
struct CapturedHubCall {
    auth_header: String,
    content_type: String,
    raw_body: String,
}

#[tokio::test]
async fn http_mercure_publisher_posts_signed_jwt_and_jsonld_form_to_hub() {
    let secret = "mercure-test-secret-key";
    let captured: Arc<Mutex<Vec<CapturedHubCall>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = Arc::clone(&captured);

    let hub_router = Router::new().route(
        "/.well-known/mercure",
        post(move |headers: HeaderMap, body: Bytes| {
            let captured = Arc::clone(&captured_clone);
            async move {
                let auth_header = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                let content_type = headers
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                let raw_body = String::from_utf8_lossy(&body).into_owned();
                captured.lock().expect("lock").push(CapturedHubCall {
                    auth_header,
                    content_type,
                    raw_body,
                });
                (StatusCode::OK, "urn:uuid:hub-event-1")
            }
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        axum::serve(listener, hub_router).await.expect("serve");
    });

    let publisher = Arc::new(HttpMercurePublisher::with_hs256_secret(
        format!("http://{addr}/.well-known/mercure"),
        secret,
    ));

    let options = MercureOptions {
        base_url: Some("https://api.example.com".to_owned()),
        private: true,
        include_collection: true,
        ..MercureOptions::default()
    };

    let decorated = MercureProcessorDecorator::new(EchoProcessor, publisher, options);
    let post_op = &ChatMessage::METADATA.operations[1];
    let ctx = ProcessContext::<ChatMessage>::new(None, None, post_op, None);
    let created = decorated
        .process(
            ChatMessage {
                id: 0,
                body: "Hello Mercure".to_owned(),
            },
            &ctx,
        )
        .await
        .expect("process")
        .expect("some");
    assert_eq!(created.id, 7);

    let calls = captured.lock().expect("lock");
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0]
            .content_type
            .contains("application/x-www-form-urlencoded")
    );
    let jwt = calls[0]
        .auth_header
        .strip_prefix("Bearer ")
        .expect("Bearer JWT");
    let decoded = decode::<HubClaims>(
        jwt,
        &DecodingKey::from_secret(secret.as_bytes()).expect("key"),
        &Validation::new(Algorithm::HS256),
    )
    .expect("valid HS256 Mercure JWT");
    assert_eq!(decoded.claims.mercure.publish, vec!["*"]);
    assert!(
        calls[0]
            .raw_body
            .contains("topic=https%3A%2F%2Fapi.example.com%2Fmessages%2F7")
    );
    assert!(
        calls[0]
            .raw_body
            .contains("topic=https%3A%2F%2Fapi.example.com%2Fmessages")
    );
    assert!(calls[0].raw_body.contains("private=on"));
    assert!(calls[0].raw_body.contains("Hello+Mercure"));

    server.abort();
}

#[tokio::test]
async fn in_memory_mercure_decorator_publishes_jsonld_on_create_and_id_tombstone_on_delete() {
    let publisher = Arc::new(InMemoryMercurePublisher::new());
    let create_dec = MercureProcessorDecorator::new(
        EchoProcessor,
        Arc::clone(&publisher),
        MercureOptions::from_metadata(ChatMessage::METADATA.mercure.unwrap()),
    );

    let post_op = &ChatMessage::METADATA.operations[1];
    let ctx = ProcessContext::<ChatMessage>::new(None, None, post_op, None);
    let saved = create_dec
        .process(
            ChatMessage {
                id: 0,
                body: "Live update".to_owned(),
            },
            &ctx,
        )
        .await
        .expect("create")
        .expect("some");

    let delete_dec = MercureProcessorDecorator::new(
        DeleteProcessor,
        Arc::clone(&publisher),
        MercureOptions::from_metadata(ChatMessage::METADATA.mercure.unwrap()),
    );
    let del_op = &ChatMessage::METADATA.operations[2];
    let del_ctx = ProcessContext::<ChatMessage>::new(None, Some(saved.clone()), del_op, None);
    let deleted = delete_dec.process(saved, &del_ctx).await.expect("delete");
    assert!(deleted.is_none());

    let updates = publisher.updates();
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0].topics, vec!["/messages/7", "/messages"]);
    let create_payload: Value = serde_json::from_str(&updates[0].data).unwrap();
    assert_eq!(create_payload["@id"], "/messages/7");
    assert_eq!(create_payload["body"], "Live update");

    assert_eq!(updates[1].topics, vec!["/messages/7", "/messages"]);
    let delete_payload: Value = serde_json::from_str(&updates[1].data).unwrap();
    assert_eq!(delete_payload, serde_json::json!({ "@id": "/messages/7" }));
}
