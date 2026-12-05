use veyrheim::ApiResource;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "BadSec",
    path = "/bad-sec",
    security = "is_granted()",
    operations(get(provider = DummyProvider)),
)]
pub struct BadSec {
    #[api(read, identifier)]
    pub id: i32,
}

pub struct DummyProvider;

fn main() {}
