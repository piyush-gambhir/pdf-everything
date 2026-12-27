"use client"

import { useMemo, useState } from "react"
import Link from "next/link"
import { Search } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { TOOLS, toolsByCategory } from "@/lib/tools/registry"
import { CATEGORY_META, type AnyToolDefinition } from "@/lib/tools/types"

const GROUPS = [...toolsByCategory().entries()]

function matches(tool: AnyToolDefinition, query: string) {
  return [tool.title, tool.description, CATEGORY_META[tool.category].label]
    .join(" ")
    .toLowerCase()
    .includes(query)
}

export function ToolExplorer() {
  const [query, setQuery] = useState("")
  const normalized = query.trim().toLowerCase()

  const groups = useMemo(
    () =>
      GROUPS.map(
        ([category, tools]) =>
          [category, tools.filter((tool) => matches(tool, normalized))] as const
      ).filter(([, tools]) => tools.length > 0),
    [normalized]
  )

  return (
    <div className="directory mx-auto w-full max-w-6xl px-4 py-8 sm:px-8 sm:py-12">
      <header className="product-banner">
        <span className="product-label">PDF Everything tools</span>
        <h1 className="text-3xl font-semibold tracking-[-0.03em] sm:text-4xl">
          What do you need to do?
        </h1>

        <div className="relative mt-6 max-w-xl">
          <Search className="pointer-events-none absolute top-1/2 left-4 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={`Search ${TOOLS.length} tools`}
            aria-label="Search PDF tools"
            className="h-12 rounded-full pl-11 text-base"
          />
        </div>
      </header>

      <div aria-live="polite" className="mt-12 space-y-12">
        {groups.map(([category, tools]) => (
          <section key={category} aria-labelledby={`group-${category}`}>
            <h2
              id={`group-${category}`}
              className="text-lg font-semibold tracking-[-0.02em]"
            >
              {CATEGORY_META[category].label}
            </h2>
            <ul className="-mx-3 mt-2 grid sm:grid-cols-2 lg:grid-cols-3">
              {tools.map(({ id, title, description, Icon }) => (
                <li key={id}>
                  <Link
                    href={`/${id}`}
                    className="group flex h-full gap-3.5 rounded-xl p-3 transition-colors hover:bg-surface-2 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                  >
                    <span className="grid size-10 shrink-0 place-items-center rounded-xl bg-surface-3 text-muted-foreground transition-colors group-hover:bg-brand-soft group-hover:text-brand">
                      <Icon className="size-[1.125rem]" strokeWidth={1.75} />
                    </span>
                    <span className="min-w-0">
                      <span className="block text-[15px] font-medium">
                        {title}
                      </span>
                      <span className="ui-body mt-0.5 block text-muted-foreground">
                        {description}
                      </span>
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          </section>
        ))}

        {groups.length === 0 && (
          <div className="rounded-2xl bg-surface-2 px-6 py-14 text-center">
            <p className="font-medium">No tool matches “{query}”</p>
            <p className="ui-body mt-1 text-muted-foreground">
              Try a word like merge, rotate, HTML or form.
            </p>
            <Button
              variant="outline"
              className="mt-5"
              onClick={() => setQuery("")}
            >
              Clear search
            </Button>
          </div>
        )}
      </div>
    </div>
  )
}
