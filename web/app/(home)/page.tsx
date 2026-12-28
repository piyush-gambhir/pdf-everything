import { ArrowRight, Crop, Files, RotateCw, Scissors, Stamp } from 'lucide-react';
import type { Viewport } from 'next';
import Link from 'next/link';
import { ServerCodeBlock } from 'fumadocs-ui/components/codeblock.rsc';

import { CodeTabs } from '@/components/code-tabs';
import { DotField } from '@/components/dot-field';
import { Section } from '@/components/section';
import { SiteFooter } from '@/components/site-footer';
import { SiteHeader } from '@/components/site-header';
import { StampPad } from '@/components/stamp-pad';
import { ToolWall } from '@/components/tool-wall';
import { Workbench } from '@/components/workbench';
import { destinations } from '@/lib/destinations';
import { CONSOLE_URL, consoleToolUrl } from '@/lib/links';
import { fieldColor } from '@/lib/theme-color';

/** The page opens on the hero, so the browser's bar starts in its colour. */
export const viewport: Viewport = { colorScheme: 'dark', themeColor: fieldColor };

const shortcuts = [
  { id: 'merge', label: 'Merge', icon: Files },
  { id: 'split', label: 'Split', icon: Scissors },
  { id: 'rotate', label: 'Rotate', icon: RotateCw },
  { id: 'crop', label: 'Crop', icon: Crop },
  { id: 'watermark', label: 'Watermark', icon: Stamp },
];

const containers = [
  {
    name: 'pdf-everything-api',
    title: 'The API',
    body: 'The one address your users and your code talk to.',
  },
  {
    name: 'pdf-everything-pdf-core-worker',
    title: 'The PDF core worker',
    body: 'Merges, splits, stamps and fills. It runs the seventeen tools that work on files.',
  },
  {
    name: 'pdf-everything-pdf-worker',
    title: 'The Chromium worker',
    body: 'Turns HTML and Markdown into PDFs.',
  },
];

const CURL = `curl --fail -X POST "$API_ORIGIN/api/v1/organize/rotate" \\
  -F "file=@input.pdf" \\
  -F 'options={"angle":90,"pages":"1-3"}' \\
  -o rotated.pdf`;

const JAVASCRIPT = `const body = new FormData();
body.append('file', pdfFile);
body.append('options', JSON.stringify({ angle: 90, pages: '1-3' }));

const response = await fetch(\`\${API_ORIGIN}/api/v1/organize/rotate\`, {
  method: 'POST',
  body,
});

const rotated = await response.arrayBuffer();`;

const PYTHON = `import json, os, requests

with open("input.pdf", "rb") as pdf:
    response = requests.post(
        f"{os.environ['API_ORIGIN']}/api/v1/organize/rotate",
        files={"file": pdf},
        data={"options": json.dumps({"angle": 90, "pages": "1-3"})},
    )

response.raise_for_status()
open("rotated.pdf", "wb").write(response.content)`;

export default function HomePage() {
  return (
    <>
      <SiteHeader overField destinations={destinations} />
      <main className="grid flex-1 grid-cols-[minmax(0,1fr)] gap-20 pb-20 sm:gap-28 sm:pb-28">
        <section className="hero">
          <div className="wrap flex flex-col items-center pt-5 text-center sm:pt-8">
            <h1 className="display">Open-source tools for every PDF</h1>
            <p className="mb-6 mt-4 max-w-[46rem] text-balance text-[1.0625rem] leading-normal sm:mb-7 sm:mt-5 sm:text-xl">
              Merge reports, reorder scans and fill forms. Work by hand in the console, or run the
              same steps through the API.
            </p>
            <div className="grid w-full max-w-[46rem] gap-2 rounded-2xl bg-page p-2 text-left text-ink">
              <ul aria-label="Go straight to a tool" className="flex flex-wrap gap-1">
                {shortcuts.map(({ id, label, icon: Icon }) => (
                  <li key={id} className="sm:flex-1">
                    <a
                      href={consoleToolUrl(id)}
                      className="flex h-11 items-center justify-center gap-2 rounded-lg px-3 text-[0.9375rem] font-medium hover:bg-accent hover:text-on-accent"
                    >
                      <Icon aria-hidden="true" className="size-4" />
                      {label}
                    </a>
                  </li>
                ))}
              </ul>
              <div className="flex flex-col gap-x-8 gap-y-3 rounded-xl bg-raised p-4 sm:flex-row sm:items-center">
                <p className="flex-1 leading-normal text-soft">
                  Look around the console here. To process files, connect it to{' '}
                  <Link href="/docs/quickstart" className="text-link">
                    your own server
                  </Link>
                  .
                </p>
                <a href={CONSOLE_URL} className="main-button">
                  Open console <ArrowRight aria-hidden="true" className="size-4" />
                </a>
              </div>
            </div>
          </div>
          <DotField />
        </section>

        <section id="demo" className="wrap">
          <h2 className="title">Drag the pages into order</h2>
          <p className="mb-8 mt-3 text-lg text-soft">
            Pick a tool and work on the sample pages. The API request changes with every move.
          </p>
          <Workbench />
        </section>

        <section className="wrap">
          <StampPad />
        </section>

        <section id="tools" className="wrap">
          <h2 className="title mb-8">All nineteen tools</h2>
          <ToolWall />
        </section>

        <Section
          id="api"
          title="Rotate a PDF by API"
          intro={
            <>
              <p>
                Every console tool has a matching REST endpoint. Work out a job by hand, then send
                the same request from your app. When an option is wrong, the error says which one.
              </p>
              <Link
                href="/docs/api-reference"
                className="text-link mt-2 inline-flex min-h-11 items-center"
              >
                API reference
              </Link>
            </>
          }
        >
          <CodeTabs
            tabs={[
              { label: 'cURL', content: <ServerCodeBlock lang="bash" code={CURL} /> },
              { label: 'JavaScript', content: <ServerCodeBlock lang="ts" code={JAVASCRIPT} /> },
              { label: 'Python', content: <ServerCodeBlock lang="python" code={PYTHON} /> },
            ]}
          />
        </Section>

        <Section
          id="self-host"
          title="Run it on your own server"
          intro={
            <>
              <p>
                Three published containers. The two workers sit behind the API and scale separately.
              </p>
              <Link
                href="/docs/deployment"
                className="text-link mt-2 inline-flex min-h-11 items-center"
              >
                Deployment guide
              </Link>
            </>
          }
        >
          <ul className="grid gap-2">
            {containers.map(({ name, title, body }) => (
              <li key={name} className="rounded-xl bg-raised px-5 py-4">
                <h3 className="text-lg font-semibold tracking-[-0.01em]">{title}</h3>
                <p className="mt-0.5 leading-relaxed text-soft">{body}</p>
                <code className="terminal mt-1.5 block text-accent-ink [overflow-wrap:anywhere]">
                  ghcr.io/piyush-gambhir/{name}
                </code>
              </li>
            ))}
          </ul>
          <p className="mt-4 leading-relaxed text-soft">
            The API doesn’t include sign-in or rate limits. Put it behind your own auth proxy before
            you expose it to the internet.
          </p>
        </Section>
      </main>
      <SiteFooter />
    </>
  );
}
