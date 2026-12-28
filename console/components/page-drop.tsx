"use client"

import { useEffect, useState } from "react"
import { UploadCloud } from "lucide-react"
import { createPortal } from "react-dom"

// Reuse the existing input change handler so file validation stays in one place.
export function PageDrop() {
  const [hint, setHint] = useState("")
  useEffect(() => {
    const stop = () => setHint("")
    function track(event: DragEvent) {
      if (!event.dataTransfer?.types.includes("Files")) return
      const field = document.querySelector<HTMLInputElement>(
        "input[data-page-drop]:enabled:not([inert] *)"
      )
      if (!field) return
      event.preventDefault()
      event.dataTransfer.dropEffect = "copy"
      if (event.type !== "drop") {
        setHint("Drop " + (field.dataset.pageDrop || "file") + " anywhere")
        return
      }
      stop()
      if (
        event.target instanceof Element &&
        event.target.closest(".upload-area[role=button]")
      )
        return
      const files = event.dataTransfer.files
      if (!files.length) return
      if (field.multiple) field.files = files
      else {
        const transfer = new DataTransfer()
        transfer.items.add(files[0])
        field.files = transfer.files
      }
      field.dispatchEvent(new Event("change", { bubbles: true }))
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
