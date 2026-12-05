import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { VeyrheimMark } from '@/components/brand-mark';
import { appName, gitConfig } from './shared';

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <span className="inline-flex items-center gap-2.5 text-[15px] font-bold tracking-[-0.028em] text-fd-foreground">
          <VeyrheimMark size={22} />
          <span>{appName}</span>
        </span>
      ),
    },
    links: [
      {
        text: 'Docs',
        url: '/docs',
        active: 'nested-url',
      },
      {
        text: 'Quickstart',
        url: '/docs/quickstart',
      },
      {
        text: 'CLI',
        url: '/docs/tooling/cli-and-codegen',
      },
      {
        text: 'Architecture',
        url: '/docs/architecture/overview',
      },
    ],
    githubUrl: `https://github.com/${gitConfig.user}/${gitConfig.repo}`,
  };
}
