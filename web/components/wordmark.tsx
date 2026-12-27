import { Files } from 'lucide-react';

export function Mark({ className }: { className?: string }) {
  return <Files className={className} aria-hidden="true" strokeWidth={1.8} />;
}

export function Wordmark() {
  return (
    <span className="product-mark">
      <Mark />
      PDF Everything
    </span>
  );
}
