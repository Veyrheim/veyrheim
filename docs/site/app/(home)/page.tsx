import Link from 'next/link';
import { VeyrheimMark } from '@/components/brand-mark';

const GUIDE_SECTIONS = [
  {
    index: '01',
    title: 'Quickstart',
    href: '/docs/quickstart',
    description:
      'Declare a resource contract, write explicit providers and processors, and launch the seeded Bookstore API.',
  },
  {
    index: '02',
    title: 'Filters, relations & validation',
    href: '/docs/guides/data-layer',
    description:
      'Exhaustive Filterable column enums, Iri and Embedded relations, subresources, garde validation, and pagination modes.',
  },
  {
    index: '03',
    title: 'Hydra, OpenAPI & documentation UIs',
    href: '/docs/guides/hydra-and-docs',
    description:
      'Automatic Hydra Entrypoint, /contexts/*, /docs.jsonld, OpenAPI 3.1, JSON Schema Draft 2020-12, Swagger UI, ReDoc, and Scalar.',
  },
  {
    index: '04',
    title: 'Security, hooks & custom operations',
    href: '/docs/guides/extensibility-and-security',
    description:
      'Compile-time security expressions, voters, JWT authenticators, lifecycle hooks, decorators, enum resources, and async queues.',
  },
  {
    index: '05',
    title: 'Real-time Mercure & HTTP caching',
    href: '/docs/guides/realtime-and-caching',
    description:
      'Mercure JSON-LD publishing, strong SHA-256 ETags, 304 Not Modified, Cache-Tags, and Varnish BAN invalidation.',
  },
  {
    index: '06',
    title: 'Testing, CLI & benchmarks',
    href: '/docs/tooling/testing',
    description:
      'In-process TestClient with schema assertions, veyrheim new / make:resource / generate:ts, and Criterion Axum benchmarks.',
  },
];

export default function HomePage() {
  return (
    <main className="w-full max-w-[1120px] mx-auto px-6 py-14 md:py-22">
      <section className="grid grid-cols-1 lg:grid-cols-[1.05fr_1.1fr] gap-12 lg:gap-14 items-start">
        <div className="pt-1 max-w-[52ch]">
          <div className="inline-flex items-center gap-2 px-2.5 py-1 rounded-[4px] border border-fd-border bg-fd-card text-xs font-mono tracking-[0.05em] uppercase text-fd-muted-foreground mb-6">
            <VeyrheimMark size={14} />
            <span>Rust Edition 2024 · JSON-LD &amp; Hydra</span>
          </div>

          <h1 className="text-4xl sm:text-5xl lg:text-[3.25rem] font-bold leading-[1.08] tracking-[-0.03em] text-fd-foreground">
            Compile-time JSON-LD and Hydra APIs for Rust.
          </h1>

          <p className="mt-6 text-base sm:text-[1.0625rem] leading-[1.68] text-fd-muted-foreground">
            Inspired by PHP API Platform, Veyrheim turns pure Rust resource contracts into Axum
            pipelines, Hydra hypermedia responses, OpenAPI 3.1 docs, real-time Mercure streams, and
            HTTP-cached endpoints — with zero ORM attributes on your resources.
          </p>

          <div className="mt-8 flex flex-wrap gap-3">
            <Link
              href="/docs"
              className="inline-flex items-center justify-center h-11 px-5 rounded-[4px] bg-[var(--vh-cta-bg)] text-[var(--vh-cta-ink)] text-sm font-semibold hover:bg-[var(--vh-cta-hover)] transition-colors"
            >
              Read the documentation
            </Link>
            <Link
              href="/docs/quickstart"
              className="inline-flex items-center justify-center h-11 px-5 rounded-[4px] border border-fd-border bg-fd-card text-fd-foreground text-sm font-medium hover:border-[var(--vh-bronze-500)] hover:text-fd-primary transition-colors"
            >
              Start quickstart
            </Link>
          </div>

          <div className="mt-10 pt-6 border-t border-fd-border flex flex-wrap gap-x-8 gap-y-2 text-sm text-fd-muted-foreground tabular-nums">
            <span>
              <strong className="font-semibold text-fd-foreground">Edition</strong> Rust 2024 (MSRV
              1.94)
            </span>
            <span>
              <strong className="font-semibold text-fd-foreground">Wire format</strong> JSON-LD &amp;
              Hydra
            </span>
            <span>
              <strong className="font-semibold text-fd-foreground">Overhead</strong> &lt;1 µs vs raw
              Axum
            </span>
          </div>
        </div>

        {/* Carved Basalt Code Monolith */}
        <div className="rounded-[4px] bg-[#15202B] border border-[#273849] border-t-[3px] border-t-[#C8923E] text-[#DCE6F2] overflow-hidden shadow-[0_18px_40px_-18px_rgba(9,15,22,0.42)]">
          <div className="flex items-center justify-between px-5 py-3 border-b border-[#273849] bg-[#111A24] text-xs font-mono text-[#A3B6C9]">
            <span className="text-[#F4F6F9]">src/book/mod.rs</span>
            <span>Pure API contract</span>
          </div>
          <pre className="p-5 overflow-x-auto text-[12.5px] leading-[1.65] font-mono">
            <code>
              <span className="text-[#DFA852]">
                #[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
              </span>
              {'\n'}
              <span className="text-[#DFA852]">#[api(</span>
              {'\n'}
              {'    '}short_name = <span className="text-[#8FD4B0]">&quot;Book&quot;</span>,{'\n'}
              {'    '}path = <span className="text-[#8FD4B0]">&quot;/api/books&quot;</span>,{'\n'}
              {'    '}types = [<span className="text-[#8FD4B0]">&quot;https://schema.org/Book&quot;</span>],{'\n'}
              {'    '}cache(etag, max_age = 30, shared_max_age = 120),{'\n'}
              {'    '}mercure,{'\n'}
              {'    '}operations({'\n'}
              {'        '}get(provider = <span className="text-[#F4E3C1]">BookItemProvider</span>),{'\n'}
              {'        '}get_collection(provider ={' '}
              <span className="text-[#F4E3C1]">BookCollectionProvider</span>),{'\n'}
              {'        '}post(processor = <span className="text-[#F4E3C1]">CreateBookProcessor</span>),{'\n'}
              {'        '}patch(provider = <span className="text-[#F4E3C1]">BookItemProvider</span>,
              processor = <span className="text-[#F4E3C1]">UpdateBookProcessor</span>),{'\n'}
              {'        '}delete(provider = <span className="text-[#F4E3C1]">BookItemProvider</span>,
              processor = <span className="text-[#F4E3C1]">DeleteBookProcessor</span>),{'\n'}
              {'    '}),{'\n'}
              <span className="text-[#DFA852]">)]</span>
              {'\n'}
              <span className="text-[#8AC4FF]">pub struct</span>{' '}
              <span className="text-[#F4E3C1]">Book</span> {'{\n'}
              {'    '}
              <span className="text-[#DFA852]">#[api(read, identifier)]</span>
              {'\n'}
              {'    '}
              <span className="text-[#8AC4FF]">pub</span> id: <span className="text-[#F4E3C1]">Uuid</span>,
              {'\n'}
              {'    '}
              <span className="text-[#DFA852]">
                #[api(read, write, filter(search = &quot;partial&quot;), sortable)]
              </span>
              {'\n'}
              {'    '}
              <span className="text-[#8AC4FF]">pub</span> title:{' '}
              <span className="text-[#F4E3C1]">String</span>,{'\n'}
              {'    '}
              <span className="text-[#DFA852]">#[api(read, write, filter(exact))]</span>
              {'\n'}
              {'    '}
              <span className="text-[#8AC4FF]">pub</span> author:{' '}
              <span className="text-[#F4E3C1]">Iri</span>&lt;
              <span className="text-[#F4E3C1]">Author</span>&gt;,{'\n'}
              {'}'}
            </code>
          </pre>
        </div>
      </section>

      {/* Carved Bronze Horizon Divider */}
      <div className="my-16 flex items-center justify-center gap-4" aria-hidden="true">
        <span className="h-px flex-1 max-w-[120px] bg-fd-border" />
        <span className="w-2.5 h-2.5 rotate-45 border-[1.5px] border-[var(--vh-bronze-500)] dark:border-[var(--vh-bronze-400)]" />
        <span className="h-px flex-1 max-w-[120px] bg-fd-border" />
      </div>

      <section>
        <div className="flex flex-col md:flex-row md:items-baseline justify-between gap-3 mb-8">
          <h2 className="text-2xl sm:text-[1.85rem] font-semibold tracking-[-0.02em] text-fd-foreground">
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
              className="group py-5 border-t border-fd-border hover:border-[var(--vh-bronze-500)] transition-colors flex flex-col gap-1.5"
            >
              <span className="flex items-baseline gap-2.5">
                <span className="font-mono text-xs font-medium text-fd-primary">{item.index}</span>
                <span className="text-lg font-semibold tracking-[-0.015em] text-fd-foreground group-hover:text-fd-primary transition-colors">
                  {item.title}
                </span>
              </span>
              <span className="text-sm leading-relaxed text-fd-muted-foreground pl-7">
                {item.description}
              </span>
            </Link>
          ))}
        </div>
      </section>
    </main>
  );
}
