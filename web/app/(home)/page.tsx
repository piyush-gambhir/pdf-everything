import { BrandIcon } from '@/components/brand-icon';
import { site } from '@/lib/site';
import {
  Files,
  Scissors,
  RotateCw,
  Crop,
  Stamp,
  ArrowRight,
  ArrowUpRight,
  Server,
  Plus,
} from 'lucide-react';
import { HomeSearch, HomeNav, HomeMotion } from './home-search';
import styles from './home.module.css';
import Link from 'next/link';
import { ServerCodeBlock } from 'fumadocs-ui/components/codeblock.rsc';

import { CodeTabs } from '@/components/code-tabs';
import { PaperRoom } from '@/components/paper-room';
import { StampPad } from '@/components/stamp-pad';
import { ToolWall } from '@/components/tool-wall';
import { Workbench } from '@/components/workbench';
import { TOOL_GROUPS } from '@/lib/tools';
import { CONSOLE_URL, consoleToolUrl } from '@/lib/links';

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
      <div data-homepage className={styles.landing}>
        <header className={styles.hero} id="home">
          <HomeMotion />
          <HomeNav>
            <Link className={styles.brand} href="#home">
              <Files />
              PDF Everything
            </Link>
            <Link href="#tools">Tools</Link>
            <Link href="#api">API</Link>

            <Link href="/docs">Docs</Link>
            <Link href="/docs/deployment">Self-host</Link>
            <HomeSearch
              items={TOOL_GROUPS.flatMap((group) =>
                group.tools.map((tool) => ({
                  title: tool.title,
                  href: consoleToolUrl(tool.id),
                  keywords: tool.description,
                })),
              )}
            />
            <a href={site.repository} className={styles.demoLink}>
              <BrandIcon name="github" /> GitHub
            </a>
          </HomeNav>
          <div className={styles.mobileLinks}>
            <Link href="/docs/deployment">
              <Server size={17} />
              Self-host
            </Link>
            <a href={site.repository}>
              <BrandIcon name="github" /> GitHub
            </a>
          </div>
          <div className={styles.pitch}>
            <div>
              <h1>Open-source tools for every PDF</h1>
              <p>
                Merge reports, reorder scans and fill forms. Work with 19 PDF tools in the console
                or run the same steps through the API.
              </p>
            </div>
            <a className={styles.pill} href={CONSOLE_URL}>
              Open console <ArrowRight />
            </a>
          </div>
          <div className={styles.art}>
            <a className={styles.pin} href="#demo">
              <strong>One PDF</strong>Merge up to 50 files
            </a>
          </div>
        </header>
        <div className={styles.grid}>
          <section className={styles.shortcuts} aria-label="Shortcuts">
            <span>Go straight to a PDF tool</span>
            <a href={consoleToolUrl('merge')}>
              <Files />
              Merge
            </a>
            <a href={consoleToolUrl('split')}>
              <Scissors />
              Split
            </a>
            <a href={consoleToolUrl('rotate')}>
              <RotateCw />
              Rotate
            </a>
            <a href={consoleToolUrl('crop')}>
              <Crop />
              Crop
            </a>
            <a href={consoleToolUrl('watermark')}>
              <Stamp />
              Watermark
            </a>
          </section>
          <section className={styles.intro}>
            <h2>A better way to handle paperwork</h2>
            <p>Combine files, pull out a chapter or turn a sideways scan upright.</p>
          </section>
          <div className={styles.cards}>
            <a data-feature href={consoleToolUrl('merge')}>
              <h3>
                Merge PDFs
                <ArrowUpRight />
              </h3>
              <p>Combine separate documents into one file in the order you choose.</p>
            </a>
            <a data-feature href={consoleToolUrl('split')}>
              <h3>
                Split a PDF
                <ArrowUpRight />
              </h3>
              <p>Save a chapter or a range of pages as a separate document.</p>
            </a>
            <a data-feature href={consoleToolUrl('rotate')}>
              <h3>
                Rotate pages
                <ArrowUpRight />
              </h3>
              <p>Correct sideways scans before you share them.</p>
            </a>
          </div>
        </div>
      </div>

      <section className={styles.showcase} id="demo">
        <div className={styles.caption}>
          <div>
            <small>Interactive demo</small>
            <h2>Drag the pages into order.</h2>
          </div>
          <p>Pick a tool and drag the sample pages. The API request changes with each edit.</p>
        </div>
        <div className={styles.stage}>
          <Workbench />
        </div>
      </section>

      <section className="px-[clamp(0.5rem,1.2vw,1.25rem)] pt-[clamp(0.5rem,1.2vw,1.25rem)]">
        <StampPad />
      </section>

      <section id="tools" className="site-container py-[clamp(6rem,13vw,12rem)]">
        <h2 className="mega mb-10 sm:mb-16">All nineteen tools</h2>
        <ToolWall />
      </section>

      <section id="self-host" className="px-[clamp(0.5rem,1.2vw,1.25rem)]">
        <PaperRoom>
          <h2 className="mega">Host the tools on your own server.</h2>
          <p>
            Run the published containers wherever you already run things. One API faces your users.
            Two workers behind it do the heavy lifting and scale separately.
          </p>
          <Link
            href="/docs/deployment"
            className="btn btn-large bg-white text-[#17181c] hover:bg-white/85"
          >
            Deployment guide
          </Link>
          <p className="room-note">
            The API doesn’t include sign-in or rate limits. Put it behind your own auth proxy before
            you expose it to the internet.
          </p>
        </PaperRoom>
      </section>

      <section id="api" className="site-container py-[clamp(6rem,13vw,12rem)]">
        <h2 className="mega max-w-[11ch]">Rotate a PDF by API.</h2>
        <div className="mt-[clamp(2.5rem,5vw,4.5rem)] grid items-start gap-10 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.7fr)] lg:gap-20">
          <div>
            <p className="story-lead">
              The console has no private endpoints. Work out a job by hand, then send the same
              request from your app. When an option is wrong, the error says which one.
            </p>
            <Link href="/docs/api-reference" className="btn btn-secondary btn-large mt-8">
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
      <section id="faq" className={styles.faq}>
        <div>
          <small>FAQ</small>
          <h2>Common questions</h2>
        </div>
        <div>
          <details>
            <summary>
              How many PDFs can I merge?
              <Plus />
            </summary>
            <p>Combine up to 50 files at once. Arrange them in the console before merging.</p>
          </details>
          <details>
            <summary>
              Can I automate a PDF task?
              <Plus />
            </summary>
            <p>
              Yes. Each console tool has a matching REST endpoint. Start with the rotation example
              above, then change the options for your documents.
            </p>
          </details>
        </div>
      </section>
    </>
  );
}
