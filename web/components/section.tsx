import type { ReactNode } from 'react';

/** A heading that stays beside its content on wide screens. */
export function Section({
  id,
  title,
  intro,
  children,
}: {
  id?: string;
  title: string;
  intro: ReactNode;
  children: ReactNode;
}) {
  return (
    <section id={id} className="wrap grid gap-x-16 gap-y-7 lg:grid-cols-[22rem_minmax(0,1fr)]">
      <div className="lg:sticky lg:top-24 lg:self-start">
        <h2 className="title">{title}</h2>
        <div className="mt-3 max-w-[34rem] leading-relaxed text-soft">{intro}</div>
      </div>
      <div className="min-w-0">{children}</div>
    </section>
  );
}
