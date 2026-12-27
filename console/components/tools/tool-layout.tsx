"use client"

import { useEffect, useMemo, useRef, useState } from "react"
import {
  CheckCircle2,
  SlidersHorizontal,
  Download,
  FileText,
  Loader2,
  RotateCcw,
} from "lucide-react"

import type { FileMeta } from "@pdf-everything/types"
import {
  HAS_SERVER,
  ApiError,
  postBinary,
  postJson,
  postText,
  fileContentUrl,
  type SplitResponse,
} from "@/lib/api"
import { formatBytes } from "@/lib/format"
import { getTool } from "@/lib/tools/registry"
import { Button } from "@/components/ui/button"
import { FileDropzone } from "./file-dropzone"
import { TextPreview } from "./text-preview"

interface ToolLayoutProps {
  toolId: string
}

type Result =
  | { kind: "binary"; url: string; filename: string; size: number }
  | { kind: "multi-files"; files: FileMeta[] }
  | { kind: "text"; text: string; filename: string; url: string; size: number }
  | { kind: "json"; json: string; url: string }

export function ToolLayout({ toolId }: ToolLayoutProps) {
  const tool = useMemo(() => getTool(toolId), [toolId])
  const [files, setFiles] = useState<File[]>([])
  const [options, setOptions] = useState<unknown>(tool?.defaultOptions)
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<Result | null>(null)
  const [error, setError] = useState<string | null>(null)
  const resultPanel = useRef<HTMLElement>(null)
  const editor = useRef<HTMLDivElement>(null)
  const request = useRef<AbortController | null>(null)

  useEffect(() => () => request.current?.abort(), [])

  useEffect(() => {
    if (result) resultPanel.current?.focus()
    if (result && result.kind !== "multi-files") {
      return () => URL.revokeObjectURL(result.url)
    }
  }, [result])

  if (!tool) return <div className="p-6">Unknown tool: {toolId}</div>
  const requiresFiles = tool.requiresFiles !== false

  const edit = () => {
    setResult(null)
    requestAnimationFrame(() => editor.current?.focus())
  }
  const reset = () => {
    setFiles([])
    setOptions(tool.defaultOptions)
    edit()
  }

  const canSubmit =
    !busy && files.length >= tool.minFiles && files.length <= tool.maxFiles

  const submit = async () => {
    const controller = new AbortController()
    request.current?.abort()
    request.current = controller
    setError(null)
    setBusy(true)
    try {
      const parsed = tool.schema.safeParse(options)
      if (!parsed.success) {
        setError(
          parsed.error.issues[0]?.message ?? "Check the options and try again."
        )
        return
      }
      const payload = {
        endpoint: tool.endpoint,
        files,
        fileFieldName: tool.fileFieldName,
        options: parsed.data,
        signal: controller.signal,
      }

      if (tool.responseType === "binary") {
        const blob = await postBinary(payload)
        controller.signal.throwIfAborted()
        const url = URL.createObjectURL(blob)
        const filename =
          tool.outputFilename?.(
            files.map((f) => f.name),
            parsed.data
          ) ?? deriveFilename(files[0]?.name, tool.id)
        setResult({ kind: "binary", url, filename, size: blob.size })
      } else if (tool.responseType === "multi-files") {
        const json = await postJson<SplitResponse>(payload)
        controller.signal.throwIfAborted()
        setResult({ kind: "multi-files", files: json.files })
      } else if (tool.responseType === "text") {
        const text = await postText(payload)
        controller.signal.throwIfAborted()
        const filename = deriveFilename(files[0]?.name, tool.id).replace(
          /\.pdf$/i,
          ".txt"
        )
        const blob = new Blob([text], { type: "text/plain" })
        setResult({
          kind: "text",
          text,
          filename,
          url: URL.createObjectURL(blob),
          size: blob.size,
        })
      } else {
        const data = await postJson<unknown>(payload)
        controller.signal.throwIfAborted()
        const json = JSON.stringify(data, null, 2)
        const blob = new Blob([json], { type: "application/json" })
        setResult({ kind: "json", json, url: URL.createObjectURL(blob) })
      }
    } catch (err) {
      if (controller.signal.aborted) return
      setError(
        err instanceof ApiError
          ? err.problem.detail || err.problem.title
          : err instanceof Error
            ? err.message
            : "The request failed. Try again."
      )
    } finally {
      if (!controller.signal.aborted) setBusy(false)
    }
  }

  const ToolIcon = tool.Icon

  return (
    <div className="mx-auto w-full max-w-6xl px-4 py-8 sm:px-8 sm:py-10">
      <div className="product-banner flex items-start gap-4">
        <span className="hidden size-12 shrink-0 place-items-center rounded-xl bg-brand-soft text-brand sm:grid">
          <ToolIcon className="size-5" strokeWidth={1.75} />
        </span>
        <div className="min-w-0">
          <h1 className="text-2xl font-semibold tracking-[-0.025em] sm:text-3xl">
            {tool.title}
          </h1>
          <p className="mt-1 text-muted-foreground">{tool.description}</p>
        </div>
      </div>

      {result ? (
        <section
          tabIndex={-1}
          ref={resultPanel}
          aria-label="Result"
          className="result-panel app-panel mt-6 p-5 sm:p-8"
        >
          <ResultView result={result} />
          <div className="mt-5 flex flex-wrap justify-center gap-2">
            <Button variant="outline" size="lg" onClick={edit}>
              <SlidersHorizontal />
              Edit settings
            </Button>
            <Button variant="ghost" size="lg" onClick={reset}>
              <RotateCcw />
              Start over
            </Button>
          </div>
        </section>
      ) : (
        <div
          ref={editor}
          tabIndex={-1}
          aria-label="Tool settings"
          role="group"
          className={
            requiresFiles
              ? "mt-8 grid grid-cols-1 items-start gap-6 lg:grid-cols-[minmax(0,1fr)_22rem]"
              : "mt-8 max-w-4xl"
          }
        >
          {requiresFiles && (
            <section aria-label="Files" className="min-w-0" inert={busy}>
              <div>
                <FileDropzone
                  files={files}
                  onChange={(next) => {
                    setError(null)
                    setFiles(next)
                  }}
                  acceptMimes={tool.acceptMimes}
                  acceptExtensions={tool.acceptExtensions}
                  multiple={tool.multiple}
                  maxFiles={tool.maxFiles}
                  reorderable={
                    tool.id === "merge" || tool.id === "images-to-pdf"
                  }
                />
              </div>
            </section>
          )}

          <section
            aria-label="Options"
            className={
              requiresFiles
                ? "app-panel overflow-hidden lg:sticky lg:top-6"
                : "app-panel overflow-hidden"
            }
          >
            <div className="p-5" inert={busy}>
              <div>
                <tool.OptionsForm
                  value={options as never}
                  onChange={(next) => {
                    setError(null)
                    setOptions(next)
                  }}
                />
              </div>
            </div>

            <div className="px-5 pb-5">
              {error && (
                <p
                  role="alert"
                  className="mb-3 rounded-xl bg-danger-soft p-3 text-sm wrap-anywhere text-danger"
                >
                  {error}
                </p>
              )}
              <Button
                className="w-full"
                size="lg"
                onClick={submit}
                disabled={!HAS_SERVER || !canSubmit}
              >
                {!HAS_SERVER ? (
                  "Server required"
                ) : busy ? (
                  <>
                    <Loader2 className="size-4 animate-spin" />
                    Processing…
                  </>
                ) : (
                  tool.title
                )}
              </Button>

              {busy && (
                <Button
                  variant="ghost"
                  className="mt-2 w-full"
                  onClick={() => {
                    request.current?.abort()
                    setBusy(false)
                  }}
                >
                  Cancel request
                </Button>
              )}
              {!busy && !canSubmit && requiresFiles && (
                <p className="ui-caption mt-2.5 text-center text-muted-foreground">
                  {files.length === 0
                    ? tool.minFiles === 1
                      ? "Choose a file to continue"
                      : `Choose at least ${tool.minFiles} files`
                    : `Add ${tool.minFiles - files.length} more ${tool.minFiles - files.length === 1 ? "file" : "files"} to continue`}
                </p>
              )}

              <p className="ui-micro mt-4 text-center font-mono break-all text-subtle-foreground">
                POST {tool.endpoint}
              </p>
            </div>
          </section>
        </div>
      )}
    </div>
  )
}

function ResultView({ result }: { result: Result }) {
  if (result.kind === "binary") {
    return (
      <div className="text-center">
        <div className="mx-auto grid size-12 place-items-center rounded-full bg-success-soft text-success">
          <CheckCircle2 className="size-5" />
        </div>
        <div>
          <h3 className="mt-4 text-2xl font-semibold">Your file is ready</h3>
          <p className="ui-body mt-1 text-muted-foreground">
            {result.filename} · {formatBytes(result.size)}
          </p>
        </div>
        <div className="mt-5 flex flex-wrap justify-center gap-2">
          <Button asChild size="lg">
            <a href={result.url} download={result.filename}>
              <Download className="size-4" />
              Download
            </a>
          </Button>
        </div>
      </div>
    )
  }
  if (result.kind === "multi-files") {
    return (
      <div className="space-y-4">
        <div className="text-center">
          <div className="mx-auto grid size-12 place-items-center rounded-full bg-success-soft text-success">
            <CheckCircle2 className="size-5" />
          </div>
          <h3 className="mt-4 text-2xl font-semibold">
            {result.files.length} files ready
          </h3>
        </div>
        <ul className="space-y-1 overflow-hidden rounded-xl bg-surface-3 p-1">
          {result.files.map((f) => (
            <li
              key={f.id}
              className="flex items-center gap-3 rounded-lg bg-surface-2 px-3 py-2.5"
            >
              <div className="min-w-0 flex-1">
                <p className="ui-body truncate font-medium">{f.originalName}</p>
                <p className="ui-caption text-muted-foreground">
                  {formatBytes(f.size)}
                </p>
              </div>
              <Button asChild variant="outline" size="sm">
                <a href={fileContentUrl(f.id)} download={f.originalName}>
                  <Download className="size-3.5" />
                  Download
                </a>
              </Button>
            </li>
          ))}
        </ul>
      </div>
    )
  }
  if (result.kind === "text") {
    return (
      <div className="space-y-4">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex items-center gap-2">
            <div className="grid size-9 place-items-center rounded-lg bg-success-soft text-success">
              <FileText className="size-5" />
            </div>
            <div>
              <p className="ui-body font-medium">{result.filename}</p>
              <p className="ui-caption text-muted-foreground">
                {formatBytes(result.size)}
              </p>
            </div>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button asChild>
              <a href={result.url} download={result.filename}>
                <Download className="size-4" />
                Download
              </a>
            </Button>
          </div>
        </div>
        <TextPreview text={result.text} />
      </div>
    )
  }
  return (
    <div className="space-y-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex items-center gap-2">
          <div className="grid size-9 place-items-center rounded-lg bg-success-soft text-success">
            <FileText className="size-5" />
          </div>
          <p className="ui-body font-medium">JSON result</p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button asChild>
            <a href={result.url} download="result.json">
              <Download className="size-4" />
              Download
            </a>
          </Button>
        </div>
      </div>
      <pre className="ui-caption max-h-96 overflow-auto rounded-xl bg-background p-4 font-mono">
        {result.json}
      </pre>
    </div>
  )
}

function deriveFilename(input: string | undefined, toolId: string): string {
  const base = (input ?? "document.pdf").replace(/\.pdf$/i, "")
  return `${base}-${toolId}.pdf`
}
