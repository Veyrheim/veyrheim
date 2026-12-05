import type { SVGProps } from 'react';

interface VeyrheimMarkProps extends Omit<SVGProps<SVGSVGElement>, 'children'> {
  size?: number;
  monochrome?: boolean;
}

/**
 * Canonical Veyrheim Bindrune Shield mark.
 * Uses semantic CSS tokens (--vh-mark-shield / --vh-mark-spire) so it adapts
 * automatically across Frost (light) and Fjord (dark) surfaces.
 */
export function VeyrheimMark({
  size = 24,
  monochrome = false,
  ...props
}: VeyrheimMarkProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
      {...props}
    >
      <path
        d="M9 14.5L18 9.5V25.73L32 42.47L46 25.73V9.5L55 14.5V29L32 56.5L9 29V14.5Z"
        fill={monochrome ? 'currentColor' : 'var(--vh-mark-shield, currentColor)'}
      />
      <path
        d="M32 7L41.2 24L32 35L22.8 24L32 7Z"
        fill={monochrome ? 'currentColor' : 'var(--vh-mark-spire, #C8923E)'}
      />
    </svg>
  );
}
