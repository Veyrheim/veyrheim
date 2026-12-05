import Link from 'next/link';

const GUIDE_SECTIONS = [
  {
    title: 'Quickstart',
    href: '/docs/quickstart',
    description:
      'Declare a resource contract, write explicit providers and processors, and launch the seeded Bookstore API.',
  },
  {
    title: 'Filters, relations & validation',
    href: '/docs/guides/data-layer',
    description:
      'Exhaustive Filterable column enums, Iri and Embedded relations, subresources, garde validation, and pagination modes.',
  },
  {
    title: 'Hydra, OpenAPI & documentation UIs',
    href: '/docs/guides/hydra-and-docs',
    description:
      'Automatic Hydra Entrypoint, /contexts/*, /docs.jsonld, OpenAPI 3.1, JSON Schema Draft 2020-12, Swagger UI, ReDoc, and Scalar.',
  },
  {
    title: 'Security, hooks & custom operations',
    href: '/docs/guides/extensibility-and-security',
    description:
      'Compile-time security expressions, voters, JWT authenticators, lifecycle hooks, decorators, enum resources, and async queues.',
  },
  {
    title: 'Real-time Mercure & HTTP caching',
    href: '/docs/guides/realtime-and-caching',
    description:
      'Mercure JSON-LD publishing, strong SHA-256 ETags, 304 Not Modified, Cache-Tags, and Varnish BAN invalidation.',
  },
  {
    title: 'Testing, CLI & benchmarks',
    href: '/docs/tooling/testing',
    description:
      'In-process TestClient with schema assertions, veyrheim new / make:resource / generate:ts, and Criterion Axum benchmarks.',
  },
];

const HERO_SNIPPET = `#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/api/books",
    types = ["https://schema.org/Book"],
    cache(etag, max_age = 30, shared_max_age = 120),
    mercure,
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, filter(search = "partial"), sortable)]
    pub title: String,
    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,
}`;

export default function HomePage() {
  return (
    <main className="w-full max-w-[1120px] mx-auto px-6 py-16 md:py-24">
      <section className="grid grid-cols-1 lg:grid-cols-[1.05fr_1.1fr] gap-12 lg:gap-14 items-start">
        <div className="pt-2 max-w-[52ch]">
          <h1 className="font-serif text-4xl sm:text-5xl lg:text-[3.4rem] font-medium leading-[1.08] tracking-[-0.028em] text-fd-foreground">
            Compile-time JSON-LD and Hydra APIs for Rust.
          </h1>
          <p className="mt-6 text-base sm:text-lg leading-relaxed text-fd-muted-foreground">
            Inspired by PHP API Platform, Veyrheim turns pure Rust resource contracts into Axum
            pipelines, Hydra hypermedia responses, OpenAPI 3.1 docs, real-time Mercure streams, and
            HTTP-cached endpoints — with zero ORM attributes on your resources.
          </p>
          <div className="mt-8 flex flex-wrap gap-3">
            <Link
              href="/docs"
              className="inline-flex items-center justify-center h-11 px-5 rounded-lg bg-fd-primary text-fd-primary-foreground text-sm font-medium hover:opacity-90 transition-opacity"
            >
              Read the documentation
            </Link>
            <Link
              href="/docs/quickstart"
              className="inline-flex items-center justify-center h-11 px-5 rounded-lg border border-fd-border bg-fd-card text-fd-foreground text-sm font-medium hover:border-fd-primary hover:text-fd-primary transition-colors"
            >
              Start quickstart
            </Link>
          </div>
          <div className="mt-10 pt-6 border-t border-fd-border flex flex-wrap gap-x-8 gap-y-2 text-sm text-fd-muted-foreground">
            <span>
              <strong className="font-medium text-fd-foreground">Edition</strong> Rust 2024 (MSRV
              1.94)
            </span>
            <span>
              <strong className="font-medium text-fd-foreground">Format</strong> JSON-LD &amp; Hydra
            </span>
            <span>
              <strong className="font-medium text-fd-foreground">Overhead</strong> &lt;1 µs vs raw
              Axum
            </span>
          </div>
        </div>

        <div className="rounded-r-xl rounded-l-sm bg-[#1E44D9] dark:bg-[#162C7A] text-white relative overflow-hidden shadow-lg">
          <div
            className="absolute inset-y-0 left-0 w-3 pointer-events-none"
            style={{
              background:
                'linear-gradient(90deg, rgba(10, 20, 74, 0.35), rgba(255, 255, 255, 0.08) 70%, transparent)',
            }}
          />
          <div className="p-6 pl-8">
            <div className="flex items-center justify-between pb-3.5 border-b border-white/20 text-xs font-mono text-white/85">
              <span>src/book/mod.rs</span>
              <span>Pure API contract</span>
            </div>
            <pre className="mt-4 overflow-x-auto text-[12.5px] leading-[1.6] font-mono text-[#EAF0FF]">
              <code>{HERO_SNIPPET}</code>
            </pre>
          </div>
        </div>
      </section>

      <section className="mt-20 pt-14 border-t border-fd-border">
        <div className="flex flex-col md:flex-row md:items-baseline justify-between gap-3 mb-8">
          <h2 className="font-serif text-3xl font-medium tracking-[-0.02em] text-fd-foreground">
            Explore the framework
          </h2>
          <p className="text-sm sm:text-base text-fd-muted-foreground">
            Full documentation, architecture decision records, and API Platform parity notes.
          </p>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-x-12">
          {GUIDE_SECTIONS.map((item) => (
            <Link
              key={item.href}
              href={item.href}
              className="group py-5 border-t border-fd-border flex flex-col gap-1.5"
            >
              <span className="font-serif text-xl font-medium text-fd-foreground group-hover:text-fd-primary transition-colors">
                {item.title}
              </span>
              <span className="text-sm leading-relaxed text-fd-muted-foreground">
                {item.description}
              </span>
            </Link>
          ))}
        </div>
      </section>
    </main>
  );
}
