import Link from 'next/link';
import {
  ArrowUpDown,
  Code2,
  Combine,
  Crop,
  Eraser,
  FileCode2,
  FileOutput,
  FileSearch,
  FileText,
  FormInput,
  Hash,
  Image as ImageIcon,
  Layers,
  LayoutGrid,
  Maximize2,
  RotateCw,
  Scissors,
  Stamp,
  Tag,
  type LucideIcon,
} from 'lucide-react';
import { ServerCodeBlock } from 'fumadocs-ui/components/codeblock.rsc';

import { CodeTabs } from '@/components/code-tabs';
import { Play } from '@/components/play';
import { Rise } from '@/components/rise';
import { ToolTiles } from '@/components/tool-tiles';
import { Workbench } from '@/components/workbench';
import { CONSOLE_URL, consoleToolUrl } from '@/lib/links';
import { TOOL_GROUPS } from '@/lib/tools';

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

// The same icons the console uses.
const ICONS: Record<string, LucideIcon> = {
  merge: Combine,
  split: Scissors,
  rotate: RotateCw,
  'remove-pages': Eraser,
  'extract-pages': FileOutput,
  reorder: ArrowUpDown,
  crop: Crop,
  watermark: Stamp,
  'page-numbers': Hash,
  metadata: Tag,
  'images-to-pdf': ImageIcon,
  'html-to-pdf': Code2,
  'markdown-to-pdf': FileCode2,
  'extract-text': FileText,
  'forms-fill': FormInput,
  'forms-extract': FileSearch,
  'forms-flatten': Layers,
  'resize-pages': Maximize2,
  'page-size-convert': LayoutGrid,
};

export default function HomePage() {
  return (
    <>
      <section className="sky">
        <div className="site-container flex flex-col items-center pt-16 pb-20 text-center sm:pt-24 sm:pb-28">
          <h1 className="display-1 max-w-5xl">
            <Rise>Every PDF tool you need, on your own server</Rise>
          </h1>
          <p className="lead mt-7 max-w-xl">
            Merge, split, stamp, convert and fill PDFs in the browser, or call the same nineteen
            tools from your code.
          </p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a href={CONSOLE_URL} className="btn btn-primary">
              Open the console
            </a>
            <Link href="/docs/quickstart" className="btn btn-secondary">
              Read the quickstart
            </Link>
          </div>
          <div className="hero-stage mt-14 w-full text-left sm:mt-20">
            <Workbench />
          </div>
        </div>
      </section>

      <section>
        <div className="site-container site-section">
          <h2 className="display-2 max-w-3xl">The small jobs that keep coming back</h2>
          <ToolTiles />
        </div>
      </section>

      <section id="tools">
        <div className="site-container site-section">
          <h2 className="display-2">Nineteen tools, grouped by job</h2>
          <div className="mt-10 sm:mt-14">
            {TOOL_GROUPS.map((group) => (
              <div
                key={group.label}
                className="grid gap-x-10 gap-y-5 border-t py-8 lg:grid-cols-[12rem_minmax(0,1fr)]"
              >
                <h3 className="display-3">{group.label}</h3>
                <ul className="-mx-3 -my-3 grid sm:grid-cols-2 lg:mx-0 lg:grid-cols-3">
                  {group.tools.map((tool) => {
                    const Icon = ICONS[tool.id] ?? FileText;
                    return (
                      <li key={tool.id}>
                        <a
                          href={consoleToolUrl(tool.id)}
                          className="focus-ring group flex h-full gap-3.5 rounded-lg p-3 transition-colors hover:bg-surface-3"
                        >
                          <Icon
                            aria-hidden
                            strokeWidth={1.75}
                            className="mt-0.5 size-[1.125rem] shrink-0 text-subtle-foreground transition-colors group-hover:text-brand"
                          />
                          <span>
                            <span className="block text-[0.9375rem] leading-snug font-medium">
                              {tool.title}
                            </span>
                            <span className="mt-1 block text-sm leading-snug text-muted-foreground">
                              {tool.description}
                            </span>
                          </span>
                        </a>
                      </li>
                    );
                  })}
                </ul>
              </div>
            ))}
          </div>
        </div>
      </section>

      <section id="api">
        <div className="site-container site-section grid items-start gap-12 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)] lg:gap-20">
          <div>
            <h2 className="display-2">What you click is what you can call</h2>
            <p className="lead mt-4">
              The console has no private endpoints. Work out a job by hand, then send the same
              request from your app. When an option is wrong, the error says which one.
            </p>
            <Link href="/docs/api-reference" className="text-link mt-6 inline-block">
              API reference
            </Link>
          </div>
          <CodeTabs
            tabs={[
              { label: 'cURL', content: <ServerCodeBlock lang="bash" code={CURL} /> },
              { label: 'JavaScript', content: <ServerCodeBlock lang="ts" code={JAVASCRIPT} /> },
              { label: 'Python', content: <ServerCodeBlock lang="python" code={PYTHON} /> },
            ]}
          />
        </div>
      </section>

      <section id="self-host" className="band dark">
        <div className="site-container site-section">
          <div className="max-w-3xl">
            <h2 className="display-2">Your documents stay on your servers</h2>
            <p className="lead mt-4">
              Run the published containers wherever you already run things. One API faces your
              users. Two workers behind it do the heavy lifting and scale separately.
            </p>
          </div>

          <Play className="mt-12 grid items-center gap-y-3 lg:grid-cols-[1fr_5rem_1fr_5rem_1fr]">
            <div className="grid gap-3">
              <Node title="Console" detail="Static site" />
              <Node title="Your app" detail="Any HTTP client" />
            </div>
            <Connector />
            <Node
              title="API gateway"
              detail="Checks requests, stores results and routes work"
              accent
            />
            <Connector flip />
            <div className="grid gap-3">
              <Node title="PDF worker" detail="17 page, edit, text and form tools" />
              <Node title="Chromium worker" detail="HTML and Markdown rendering" />
            </div>
          </Play>

          <p className="mt-10 max-w-2xl text-[0.9375rem] leading-relaxed text-muted-foreground">
            The API doesn’t include sign-in or rate limits. Put it behind your own auth proxy before
            you expose it to the internet.{' '}
            <Link href="/docs/deployment" className="text-link text-foreground">
              Deployment guide
            </Link>
          </p>
        </div>
      </section>
    </>
  );
}

function Node({
  title,
  detail,
  accent = false,
}: {
  title: string;
  detail: string;
  accent?: boolean;
}) {
  return (
    <div className={`rounded-xl border bg-surface-2 p-5 ${accent ? 'border-brand' : ''}`}>
      <p className="display-3">{title}</p>
      <p className="mt-1 text-sm text-muted-foreground">{detail}</p>
    </div>
  );
}

/** Two boxes on one side joined to a single box on the other. */
function Connector({ flip = false }: { flip?: boolean }) {
  return (
    <svg
      viewBox="0 0 80 100"
      preserveAspectRatio="none"
      aria-hidden
      className={`hidden h-28 w-full lg:block ${flip ? '-scale-x-100' : ''}`}
    >
      <path
        d="M0 4H28Q40 4 40 16V84Q40 96 28 96H0M40 50H80"
        fill="none"
        stroke="var(--border-strong)"
        vectorEffect="non-scaling-stroke"
      />
      {['M0 4H28Q40 4 40 16V50H80', 'M0 96H28Q40 96 40 84V50H80'].map((path) => (
        <path
          key={path}
          d={path}
          className={flip ? 'flow [animation-direction:reverse]' : 'flow'}
          fill="none"
          stroke="var(--brand)"
          strokeWidth="3"
          strokeLinecap="round"
          vectorEffect="non-scaling-stroke"
        />
      ))}
    </svg>
  );
}
