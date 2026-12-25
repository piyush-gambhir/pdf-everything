import Link from "next/link"

import { Button } from "@/components/ui/button"

export default function NotFound() {
  return (
    <div className="mx-auto w-full max-w-6xl px-4 py-8 sm:px-8 sm:py-10">
      <h1 className="text-2xl font-semibold tracking-[-0.025em] sm:text-3xl">
        This page does not exist
      </h1>
      <p className="mt-2 text-muted-foreground">
        The address may have changed. All tools are on one page.
      </p>
      <Button asChild className="mt-6">
        <Link href="/">See all tools</Link>
      </Button>
    </div>
  )
}
