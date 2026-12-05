use veyrheim::ApiResource;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "BadStatus",
    path = "/bad-status",
    operations(
        post(processor = BadProcessor, status = 999),
    ),
)]
pub struct BadStatus {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub name: String,
}

pub struct BadProcessor;

fn main() {}
