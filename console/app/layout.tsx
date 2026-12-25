import type { Metadata, Viewport } from "next"
import type { ReactNode } from "react"
import { Geist, Geist_Mono } from "next/font/google"

import "./globals.css"
import { ThemeProvider } from "@/components/theme-provider"
import { SiteSidebar } from "@/components/site-sidebar"
import { SiteHeader } from "@/components/site-header"
import { Toaster } from "@/components/ui/sonner"
import { HAS_SERVER } from "@/lib/api"
import { DOCS_URL } from "@/lib/links"
import { cn } from "@/lib/utils"

const geist = Geist({
  subsets: ["latin"],
  variable: "--font-sans",
})
const fontMono = Geist_Mono({ subsets: ["latin"], variable: "--font-mono" })

export const metadata: Metadata = {
  metadataBase: new URL(
    "https://projects.piyushgambhir.com/pdf-everything/console"
  ),
  title: "PDF tools · pdf-everything",
  description:
    "Nineteen PDF tools in the browser, running on the same API your code can call.",
  alternates: { canonical: "./" },
  openGraph: {
    type: "website",
    siteName: "pdf-everything",
    url: "./",
    images: [
      {
        url: "https://projects.piyushgambhir.com/pdf-everything/og.png",
        width: 1200,
        height: 630,
        alt: "Every PDF tool you need, on your own server",
      },
    ],
  },
  twitter: {
    card: "summary_large_image",
    images: ["https://projects.piyushgambhir.com/pdf-everything/og.png"],
  },
}

export const viewport: Viewport = {
  themeColor: [
    { media: "(prefers-color-scheme: light)", color: "#ffffff" },
    { media: "(prefers-color-scheme: dark)", color: "#0a0a0a" },
  ],
}

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html
      lang="en"
      suppressHydrationWarning
      className={cn(
        "antialiased",
        fontMono.variable,
        "font-sans",
        geist.variable
      )}
    >
      <body>
        <ThemeProvider>
          <div className="flex h-svh overflow-hidden">
            <SiteSidebar />
            <div className="flex min-w-0 flex-1 flex-col">
              <SiteHeader />
              {HAS_SERVER ? null : (
                <p className="border-b bg-muted px-4 py-3 text-sm sm:px-8">
                  You can look around, but no PDF server is connected here and
                  nothing is uploaded.{" "}
                  <a
                    href={`${DOCS_URL}quickstart/`}
                    className="font-medium underline underline-offset-4"
                  >
                    Run your own to use the tools
                  </a>
                </p>
              )}
              <main className="scroll-subtle flex-1 overflow-y-auto">
                {children}
              </main>
            </div>
          </div>
          <Toaster richColors position="top-right" />
        </ThemeProvider>
      </body>
    </html>
  )
}
