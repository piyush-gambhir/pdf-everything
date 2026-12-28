import type { ComponentType } from "react"
import type { LucideIcon } from "lucide-react"
import type { ZodType } from "zod"

export type ToolCategory =
  "organize" | "edit" | "convert-to" | "convert-from" | "forms" | "misc"

export const CATEGORY_META: Record<ToolCategory, { label: string }> = {
  organize: { label: "Organize" },
  edit: { label: "Edit" },
  "convert-to": { label: "Convert to PDF" },
  "convert-from": { label: "Convert from PDF" },
  forms: { label: "Forms" },
  misc: { label: "Other" },
}

export const singlePdfInput = {
  acceptMimes: ["application/pdf"],
  acceptExtensions: [".pdf"],
  multiple: false,
  minFiles: 1,
  maxFiles: 1,
  fileFieldName: "file" as const,
}

export interface OptionsFormProps<TOptions> {
  value: TOptions
  onChange: (next: TOptions) => void
}

export interface ToolDefinition<TOptions> {
  id: string
  category: ToolCategory
  title: string
  description: string
  Icon: LucideIcon
  acceptMimes: string[]
  acceptExtensions: string[]
  multiple: boolean
  minFiles: number
  maxFiles: number
  requiresFiles?: boolean
  endpoint: string
  fileFieldName: "file" | "files"
  schema: ZodType<TOptions, unknown>
  defaultOptions: TOptions
  OptionsForm: ComponentType<OptionsFormProps<TOptions>>
  responseType: "binary" | "multi-files" | "text" | "json"
  outputFilename?: (inputs: string[], options: TOptions) => string
}

export type AnyToolDefinition = ToolDefinition<unknown>
