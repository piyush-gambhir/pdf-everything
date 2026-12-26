import Link from 'next/link';
import { ServerCodeBlock } from 'fumadocs-ui/components/codeblock.rsc';

import { CardFan } from '@/components/card-fan';
import { CodeTabs } from '@/components/code-tabs';
import { PaperRoom } from '@/components/paper-room';
import { ReportPage } from '@/components/report-page';
import { StampPad } from '@/components/stamp-pad';
import { ToolWall } from '@/components/tool-wall';
import { Workbench } from '@/components/workbench';
import { CONSOLE_URL } from '@/lib/links';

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
      <section className="sky">
        <div className="hero-copy site-container flex flex-col items-center pt-14 text-center">
          <h1 className="display-1 max-w-3xl">Every PDF tool you need, on your own server</h1>
          <p className="lead mt-5 max-w-lg">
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
        </div>
        <div className="mt-12 sm:mt-14">
          <CardFan
            cards={[0, 1, 2, 3, 4, 5].map((page) => (
              <ReportPage key={page} index={page} />
            ))}
          />
        </div>
      </section>

      <section className="site-container py-[clamp(5rem,11vw,10rem)]">
        <h2 className="mega mb-[clamp(2rem,4vw,3.5rem)] max-w-[12ch]">Now put them in order.</h2>
        <Workbench />
      </section>

      <section className="px-[clamp(0.5rem,1.2vw,1.25rem)] pt-[clamp(0.5rem,1.2vw,1.25rem)]">
        <StampPad />
      </section>

      <section id="tools" className="site-container py-[clamp(6rem,13vw,12rem)]">
        <h2 className="mb-8 text-lg font-medium sm:mb-10">All nineteen tools</h2>
        <ToolWall />
      </section>

      <section id="self-host" className="px-[clamp(0.5rem,1.2vw,1.25rem)]">
        <PaperRoom>
          <h2 className="mega">Nothing leaves the room.</h2>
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
        <h2 className="mega max-w-[11ch]">What you click is what you can call.</h2>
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
    </>
  );
}
