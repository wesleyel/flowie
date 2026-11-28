// The formulas of the bullet being edited, drawn under its line as it is typed (the desktop's
// live preview).
import { useLayoutEffect, useRef } from "preact/hooks";
import { renderMath } from "./markup/math";

export interface Formula {
  source: string;
  display: boolean;
}

function FormulaView({ source, display }: Formula) {
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => renderMath(ref.current!, source, display), [source, display]);
  return <span ref={ref} class="math" />;
}

export function MathPreview({ formulas }: { formulas: Formula[] }) {
  if (!formulas.length) return null;
  return (
    <div class="math-preview" contentEditable={false}>
      {formulas.map((formula, i) => (
        <FormulaView key={i} {...formula} />
      ))}
    </div>
  );
}
