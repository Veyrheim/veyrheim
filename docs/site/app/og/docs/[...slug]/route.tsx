import { ImageResponse } from 'next/og';
import { notFound } from 'next/navigation';
import { source } from '@/lib/source';
import { appName, getPageImageUrl } from '@/lib/shared';

export const revalidate = false;

export async function GET(_req: Request, { params }: RouteContext<'/og/docs/[...slug]'>) {
  const { slug } = await params;
  const page = source.getPage(slug.slice(0, -1));
  if (!page) notFound();

  return new ImageResponse(
    (
      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          width: '100%',
          height: '100%',
          backgroundColor: '#0E161E',
          color: '#F4F6F9',
          padding: '64px 76px',
          borderTop: '8px solid #C8923E',
          fontFamily: 'sans-serif',
        }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: '16px',
          }}
        >
          <svg
            width="44"
            height="44"
            viewBox="0 0 64 64"
            fill="none"
            xmlns="http://www.w3.org/2000/svg"
          >
            <path
              d="M9 14.5L18 9.5V25.73L32 42.47L46 25.73V9.5L55 14.5V29L32 56.5L9 29V14.5Z"
              fill="#F4F6F9"
            />
            <path d="M32 7L41.2 24L32 35L22.8 24L32 7Z" fill="#DFA852" />
          </svg>
          <span
            style={{
              fontSize: '34px',
              fontWeight: 700,
              letterSpacing: '-0.03em',
              color: '#F4F6F9',
            }}
          >
            {appName}
          </span>
          <span
            style={{
              marginLeft: 'auto',
              fontSize: '18px',
              fontWeight: 500,
              letterSpacing: '0.08em',
              textTransform: 'uppercase',
              color: '#DFA852',
              backgroundColor: '#15202B',
              border: '1px solid #273849',
              borderRadius: '4px',
              padding: '8px 14px',
            }}
          >
            Documentation
          </span>
        </div>

        <div
          style={{
            display: 'flex',
            flexDirection: 'column',
            marginTop: 'auto',
            marginBottom: 'auto',
            gap: '20px',
          }}
        >
          <div
            style={{
              fontSize: '64px',
              fontWeight: 700,
              lineHeight: 1.1,
              letterSpacing: '-0.03em',
              color: '#F4F6F9',
            }}
          >
            {page.data.title}
          </div>
          {page.data.description && (
            <div
              style={{
                fontSize: '28px',
                lineHeight: 1.45,
                color: '#A3B6C9',
                maxWidth: '940px',
              }}
            >
              {page.data.description}
            </div>
          )}
        </div>

        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            borderTop: '1px solid #273849',
            paddingTop: '24px',
            fontSize: '20px',
            color: '#7C92A8',
          }}
        >
          <span>Compile-time JSON-LD &amp; Hydra REST Framework for Rust</span>
          <span style={{ color: '#DFA852' }}>veyrheim.dev</span>
        </div>
      </div>
    ),
    {
      width: 1200,
      height: 630,
    },
  );
}

export function generateStaticParams() {
  return source.getPages().map((page) => ({
    lang: page.locale,
    slug: getPageImageUrl(page).segments,
  }));
}
