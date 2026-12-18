import type { ReactNode } from "react";

export function Card(props: { title: string; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className="card">
      <div className="card-row">
        <h2 className="card-title">{props.title}</h2>
        {props.aside}
      </div>
      {props.children}
    </section>
  );
}

export function Slider(props: {
  label: string;
  value: number;
  text: string;
  max: number;
  step: number;
  disabled?: boolean;
  onChange: (value: number) => void;
  /** The value was let go of, as opposed to still being dragged. */
  onCommit?: () => void;
}) {
  return (
    <label className="field">
      <span className="card-row">
        <span className="field-label">{props.label}</span>
        <span className="field-value">{props.text}</span>
      </span>
      <input
        type="range"
        min={0}
        max={props.max}
        step={props.step}
        value={props.value}
        disabled={props.disabled}
        onChange={(event) => props.onChange(Number(event.target.value))}
        onPointerUp={props.onCommit}
        onKeyUp={props.onCommit}
      />
    </label>
  );
}

export function Select<T extends string>(props: {
  label: string;
  value: T;
  options: readonly T[];
  describe?: (option: T) => string;
  onChange: (value: T) => void;
}) {
  return (
    <label className="field">
      <span className="field-label">{props.label}</span>
      <select
        className="input"
        value={props.value}
        onChange={(event) => props.onChange(event.target.value as T)}
      >
        {props.options.map((option) => (
          <option key={option} value={option}>
            {props.describe?.(option) ?? option}
          </option>
        ))}
      </select>
    </label>
  );
}

export function Checkbox(props: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="checkbox">
      <input
        type="checkbox"
        checked={props.checked}
        onChange={(event) => props.onChange(event.target.checked)}
      />
      <span>
        {props.label}
        {props.hint && <span className="hint">{props.hint}</span>}
      </span>
    </label>
  );
}
