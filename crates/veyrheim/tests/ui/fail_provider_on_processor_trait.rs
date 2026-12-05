use veyrheim::{ApiError, ApiResource, ProcessContext, Processor, provider};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Widget",
    path = "/widgets",
    operations(post(processor = CreateWidgetProcessor)),
)]
pub struct Widget {
    #[api(read, identifier)]
    pub id: i32,
}

#[provider]
impl Processor<Widget> for CreateWidgetProcessor {
    async fn process(
        &self,
        widget: Widget,
        _ctx: &ProcessContext<Widget>,
    ) -> Result<Option<Widget>, ApiError> {
        Ok(Some(widget))
    }
}

fn main() {}
