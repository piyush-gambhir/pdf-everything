"use client"

import Link from "next/link"
import { usePathname } from "next/navigation"
import { LayoutGrid } from "lucide-react"

import { Wordmark } from "@/components/wordmark"
import { toolsByCategory } from "@/lib/tools/registry"
import { CATEGORY_META } from "@/lib/tools/types"
import { cn } from "@/lib/utils"

const GROUPS = [...toolsByCategory().entries()]

const itemClass =
  "ui-body flex h-9 items-center gap-2.5 rounded-lg px-2.5 text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring aria-[current=page]:bg-sidebar-accent aria-[current=page]:font-medium aria-[current=page]:text-foreground"

export function ToolNav({ onNavigate }: { onNavigate?: () => void }) {
  const current = usePathname().replace(/^\/+|\/+$/g, "")

  return (
    <nav aria-label="Tools" className="px-3 pb-6">
      <Link
        href="/"
        onClick={onNavigate}
        aria-current={current === "" ? "page" : undefined}
        className={itemClass}
      >
        <LayoutGrid className="size-4" />
        All tools
      </Link>
      {GROUPS.map(([category, tools]) => (
        <div key={category} className="mt-5">
          <p className="ui-caption px-2.5 pb-1 font-semibold">
            {CATEGORY_META[category].label}
          </p>
          <ul>
            {tools.map(({ id, title, Icon }) => (
              <li key={id}>
                <Link
                  href={`/${id}`}
                  onClick={onNavigate}
                  aria-current={current === id ? "page" : undefined}
                  className={itemClass}
                >
                  <Icon
                    className={cn(
                      "size-4 shrink-0",
                      current === id && "text-brand"
                    )}
                    strokeWidth={1.75}
                  />
                  <span className="truncate">{title}</span>
                </Link>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </nav>
  )
}

export function SiteSidebar() {
  return (
    <aside className="hidden h-full w-64 shrink-0 flex-col border-r bg-sidebar md:flex">
      <div className="flex h-16 shrink-0 items-center px-5">
        <Link
          href="/"
          className="flex rounded-md focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring"
        >
          <Wordmark />
        </Link>
      </div>
      <div className="scroll-subtle min-h-0 flex-1 overflow-y-auto pt-1">
        <ToolNav />
      </div>
    </aside>
  )
}
