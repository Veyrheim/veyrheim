//! Binary entry point for the Veyrheim bookstore example.

fn main() {
    println!(
        "Veyrheim bookstore example {} (media type: {})",
        bookstore::VERSION,
        veyrheim::jsonld::JSONLD_MEDIA_TYPE
    );
}
