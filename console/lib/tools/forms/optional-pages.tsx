import { useId } from "react"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"

export function OptionalPages({
  value,
  onChange,
}: {
  value: string | undefined
  onChange: (pages: string | undefined) => void
}) {
  const id = useId()
  return (
    <>
      <Label htmlFor={id}>Pages (optional)</Label>
      <Input
        id={id}
        placeholder="all pages"
        value={value ?? ""}
        onChange={(e) => onChange(e.target.value || undefined)}
      />
    </>
  )
}
