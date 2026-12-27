"use client"

import { useState, useEffect, useRef } from "react"
import Link from "next/link"
import { usePathname } from "next/navigation"
import { Menu, X } from "lucide-react"

import { ToolNav } from "@/components/site-sidebar"
import { Button } from "@/components/ui/button"
import { Wordmark } from "@/components/wordmark"
import { DOCS_URL } from "@/lib/links"
import { TOOLS } from "@/lib/tools/registry"

export function SiteHeader() {
  const [open, setOpen] = useState(false)
  const menuButton = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (!open) return
    function close(event: KeyboardEvent) {
      if (event.key === "Escape") {
        setOpen(false)
        menuButton.current?.focus()
      }
    }
    document.addEventListener("keydown", close)
    return () => document.removeEventListener("keydown", close)
  }, [open])
  const id = usePathname().replace(/^\/+|\/+$/g, "")
  const tool = TOOLS.find((item) => item.id === id)

  return (
    <>
      <header className="workbar flex h-16 shrink-0 items-center gap-3 px-4 sm:px-8">
        <Link href="/" className="flex rounded-md md:hidden">
          <Wordmark />
        </Link>
        <p className="ui-body hidden text-muted-foreground md:block">
          {tool ? (
            <>
              <Link href="/" className="hover:text-foreground">
                All tools
              </Link>
              <span className="mx-2 text-subtle-foreground">/</span>
              <span className="text-foreground">{tool.title}</span>
            </>
          ) : (
            "Console"
          )}
        </p>

        <div className="ml-auto flex items-center gap-1">
          <Button asChild variant="ghost">
            <a href={DOCS_URL}>Docs</a>
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="md:hidden"
            aria-label={open ? "Close tools" : "Open tools"}
            ref={menuButton}
            aria-expanded={open}
            onClick={() => setOpen((value) => !value)}
          >
            {open ? <X className="size-5" /> : <Menu className="size-5" />}
          </Button>
        </div>
      </header>
      {open && (
        <div className="mobile-tools fixed inset-x-0 top-16 bottom-0 z-40 overflow-y-auto bg-background pt-3 md:hidden">
          <ToolNav onNavigate={() => setOpen(false)} />
        </div>
      )}
    </>
  )
}
