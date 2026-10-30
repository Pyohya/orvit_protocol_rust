// 설정 화면의 카드 묶음과 행 (Linear 설정과 같은 모양)

import type { ReactNode } from "react";
import { Card, cx } from "../components/ui";

// A titled group of rows on a card, like Linear's settings sections.
export function Group({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section className="mt-10">
      {title && <h2 className="mb-4 text-lg font-medium text-fg">{title}</h2>}
      <Card>{children}</Card>
    </section>
  );
}

// Label and description on the left, control on the right, hairline between rows.
export function Row({ label, help, children, dim }: { label: string; help?: string; children?: ReactNode; dim?: boolean }) {
  return (
    <div
      className={cx(
        "relative flex min-h-[66px] items-center justify-between gap-6 p-4 transition-opacity",
        "after:absolute after:inset-x-4 after:bottom-0 after:h-px after:bg-edge-soft last:after:hidden",
        dim && "pointer-events-none opacity-45",
      )}
    >
      <div className="min-w-0">
        <div className="font-medium text-fg">{label}</div>
        {help && <div className="mt-0.5 text-sm break-keep text-desc">{help}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-2">{children}</div>
    </div>
  );
}
