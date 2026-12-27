"use client"

import { useEffect, useState } from "react"
import { UploadCloud } from "lucide-react"
import { createPortal } from "react-dom"

// Reuse the existing input change handler so file validation stays in one place.
export function PageDrop() {
  const [hint, setHint] = useState("")
  useEffect(() => {
    const inputs = () =>
      Array.from(
        document.querySelectorAll<HTMLInputElement>("input[data-page-drop]")
      ).filter((node) => !node.disabled && !node.closest("[inert]"))
    const stop = () => setHint("")
    function track(event: DragEvent) {
      if (!event.dataTransfer?.types.includes("Files")) return
      const fields = inputs()
      if (!fields.length) return
      event.preventDefault()
      event.dataTransfer.dropEffect = "copy"
      const target =
        event.target instanceof Element
          ? event.target
              .closest("[data-file-area]")
              ?.querySelector<HTMLInputElement>("input[data-page-drop]")
          : null
      const field =
        target ??
        fields.find((item) => !item.hasAttribute("data-filled")) ??
        fields[0]
      const label = field.dataset.pageDrop || "file"
      if (event.type !== "drop") {
        setHint(
          fields.length > 1
            ? "Drop on the desired input or drop anywhere for " + label
            : "Drop " + label + " anywhere"
        )
        return
      }
      stop()
      if (
        event.target instanceof Element &&
        event.target.closest(".upload-area[role=button]")
      )
        return
      const files = Array.from(event.dataTransfer.files)
      const destinations =
        target || field.multiple || files.length === 1 ? [field] : fields
      destinations.forEach((item, index) => {
        if (!files[index]) return
        const transfer = new DataTransfer()
        for (const file of item.multiple ? files : [files[index]])
          transfer.items.add(file)
        item.files = transfer.files
        item.dispatchEvent(new Event("change", { bubbles: true }))
      })
    }
    function leave(e: DragEvent) {
      if (!e.relatedTarget) stop()
    }
    window.addEventListener("dragenter", track)
    window.addEventListener("dragover", track)
    window.addEventListener("drop", track)
    window.addEventListener("dragleave", leave)
    window.addEventListener("dragend", stop)
    window.addEventListener("blur", stop)
    return () => {
      window.removeEventListener("dragenter", track)
      window.removeEventListener("dragover", track)
      window.removeEventListener("drop", track)
      window.removeEventListener("dragleave", leave)
      window.removeEventListener("dragend", stop)
      window.removeEventListener("blur", stop)
    }
  }, [])
  return hint
    ? createPortal(
        <div role="status" className="page-drop">
          <div>
            <UploadCloud size={36} />
            {hint}
          </div>
        </div>,
        document.body
      )
    : null
}
