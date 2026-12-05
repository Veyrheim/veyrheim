use veyrheim::ApiResource;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(post()),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
}

fn main() {}
