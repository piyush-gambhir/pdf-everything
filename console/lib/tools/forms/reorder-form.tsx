"use client"

import { useId } from "react"
import type { ReorderOptions } from "@pdf-everything/types"
import { Label } from "@/components/ui/label"
import { CommaListInput } from "./comma-list-input"
import type { OptionsFormProps } from "../types"

export function ReorderOptionsForm({
  value,
  onChange,
}: OptionsFormProps<ReorderOptions>) {
  const orderId = useId()

  return (
    <div className="space-y-2">
      <Label htmlFor={orderId}>New page order</Label>
      <CommaListInput
        id={orderId}
        placeholder="3, 1, 2, 4"
        value={value.order}
        onChange={(items) => onChange({ order: items.map(Number) })}
      />
      <p className="ui-caption text-muted-foreground">
        Comma-separated permutation of all page numbers (e.g.{" "}
        <code>3,1,2,4</code> for a 4-page PDF).
      </p>
    </div>
  )
}
