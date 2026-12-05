import type { Metadata } from 'next';
import { JetBrains_Mono, Plus_Jakarta_Sans } from 'next/font/google';
import { Provider } from '@/components/provider';
import './global.css';

const jakarta = Plus_Jakarta_Sans({
  subsets: ['latin'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-jakarta',
});

const jetbrains = JetBrains_Mono({
  subsets: ['latin'],
  weight: ['400', '500'],
  variable: '--font-jetbrains',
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
      className={`${jakarta.variable} ${jetbrains.variable} font-sans`}
      suppressHydrationWarning
    >
      <body className="flex flex-col min-h-screen antialiased">
        <Provider>{children}</Provider>
      </body>
    </html>
  );
}
