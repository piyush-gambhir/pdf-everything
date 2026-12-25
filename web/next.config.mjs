import { createMDX } from 'fumadocs-mdx/next';

const withMDX = createMDX();

// Extra hostnames allowed to load dev assets, e.g. a Tailscale or tunnel host.
const allowedDevOrigins = process.env.DEV_ORIGINS?.split(',')
  .map((host) => host.trim())
  .filter(Boolean);

/** @type {import('next').NextConfig} */
const config = {
  experimental: { agentUpgrade: 'security' },
  output: 'export',
  basePath: '/pdf-everything',
  trailingSlash: true,
  reactStrictMode: true,
  allowedDevOrigins,
  images: { unoptimized: true },
};

export default withMDX(config);
