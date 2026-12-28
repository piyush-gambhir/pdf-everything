import Link from 'next/link';
import { GithubIcon } from '@/components/github-icon';
import { site } from '@/lib/site';
import { CONSOLE_URL } from '@/lib/links';

const item = 'inline-flex min-h-11 min-w-11 items-center gap-2 hover:text-ink';

export function SiteFooter() {
  return (
    <footer className="bg-raised">
      <div className="wrap grid gap-5 py-10 text-[0.9375rem] text-soft">
        <nav aria-label="Footer" className="flex flex-wrap gap-x-7">
          {site.footer.map(({ label, href }) =>
            // The console is a separate app, so the router must stay out of it.
            href.startsWith('/') && href !== CONSOLE_URL ? (
              <Link key={label} href={href} className={item}>
                {label}
              </Link>
            ) : (
              <a key={label} href={href} className={item}>
                {label === 'GitHub' ? <GithubIcon /> : null}
                {label}
              </a>
            ),
          )}
        </nav>
        <p className="text-sm leading-relaxed">
          Open source under the MIT license. See also{' '}
          <a href={site.sisters[0]!.href} className="text-link">
            {site.sisters[0]!.label}
          </a>{' '}
          and{' '}
          <a href={site.sisters[1]!.href} className="text-link">
            {site.sisters[1]!.label}
          </a>
          .
        </p>
        <p className="text-sm">
          © {new Date().getFullYear()} {site.name}. Built by{' '}
          <a href="https://www.piyushgambhir.com" className="text-link">
            Piyush Gambhir
          </a>
          .
        </p>
      </div>
    </footer>
  );
}
