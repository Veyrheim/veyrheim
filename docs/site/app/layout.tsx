import type { Metadata } from 'next';
import { JetBrains_Mono, Newsreader, Plus_Jakarta_Sans } from 'next/font/google';
import { Provider } from '@/components/provider';
import './global.css';

const sans = Plus_Jakarta_Sans({
  subsets: ['latin'],
  variable: '--font-sans',
});

const serif = Newsreader({
  subsets: ['latin'],
  variable: '--font-serif',
});

const mono = JetBrains_Mono({
  subsets: ['latin'],
  variable: '--font-mono',
});

export const metadata: Metadata = {
  metadataBase: new URL(process.env.NEXT_PUBLIC_SITE_URL ?? 'https://veyrheim.dev'),
  title: {
    default: 'Veyrheim — Compile-Time JSON-LD / Hydra REST Framework for Rust',
    template: '%s — Veyrheim',
  },
  description:
    'A compile-time JSON-LD and Hydra REST API framework for Rust (Edition 2024) inspired by PHP API Platform.',
};

export default function Layout({ children }: LayoutProps<'/'>) {
  return (
    <html
      lang="en"
      className={`${sans.variable} ${serif.variable} ${mono.variable} font-sans`}
      suppressHydrationWarning
    >
      <body className="flex flex-col min-h-screen">
        <Provider>{children}</Provider>
      </body>
    </html>
  );
}
