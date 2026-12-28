import { useState } from "react"
import { Input } from "@/components/ui/input"

// Keep separators and whitespace while editing, even when the parsed list
// hasn't changed. On blur, display the normalized value from the form.
export function CommaListInput({
  id,
  value,
  placeholder,
  onChange,
}: {
  id: string
  value: readonly (string | number)[]
  placeholder?: string
  onChange: (items: string[]) => void
}) {
  const [draft, setDraft] = useState<string | null>(null)
  return (
    <Input
      id={id}
      placeholder={placeholder}
      value={draft ?? value.join(", ")}
      onChange={(event) => {
        const text = event.target.value
        setDraft(text)
        onChange(
          text
            .split(",")
            .map((entry) => entry.trim())
            .filter(Boolean)
        )
      }}
      onBlur={() => setDraft(null)}
    />
  )
}
