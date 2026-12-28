"use client"

import { useId } from "react"
import type { CropOptions } from "@pdf-everything/types"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { OptionalPages } from "./optional-pages"
import type { OptionsFormProps } from "../types"

export function CropOptionsForm({
  value,
  onChange,
}: OptionsFormProps<CropOptions>) {
  const id = useId()

  const update = (key: keyof CropOptions["marginPoints"], n: number) =>
    onChange({ ...value, marginPoints: { ...value.marginPoints, [key]: n } })

  return (
    <div className="space-y-3">
      <div className="grid gap-3 sm:grid-cols-2">
        {(["top", "right", "bottom", "left"] as const).map((side) => (
          <div key={side}>
            <Label htmlFor={id + side}>
              {side.charAt(0).toUpperCase() + side.slice(1)} (pt)
            </Label>
            <Input
              id={id + side}
              type="number"
              min={0}
              value={value.marginPoints[side]}
              onChange={(e) => update(side, Number(e.target.value) || 0)}
            />
          </div>
        ))}
      </div>
      <div>
        <OptionalPages
          value={value.pages}
          onChange={(pages) => onChange({ ...value, pages })}
        />
        <p className="ui-caption mt-1 text-muted-foreground">
          72pt = 1 inch. Leave pages blank for all.
        </p>
      </div>
    </div>
  )
}
