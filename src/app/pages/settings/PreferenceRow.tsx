import type { ReactNode } from 'react'
import { Separator } from '@heroui/react'

export function PreferenceRow({
  title,
  desc,
  children,
}: {
  title: string
  desc?: ReactNode
  children: ReactNode
}) {
  return (
    <>
      <Separator className="ct-setting-row-separator" elementType="hr" isDecorative />
      <div className="ct-setting-row">
        <div className="ct-setting-copy">
          <div className="ct-setting-title">{title}</div>
          {desc && <div className="ct-setting-desc">{desc}</div>}
        </div>
        <div className="ct-setting-control">{children}</div>
      </div>
    </>
  )
}
