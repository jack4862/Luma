import { cx } from '../cx';

export interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
  id?: string;
}

/** 开关：整行可点，命中高度 ≥ 44px。 */
export function Switch({ checked, onChange, label, description, disabled = false, id }: SwitchProps) {
  return (
    <div className={cx('switch', disabled && 'switch--disabled')}>
      <div className="switch__text">
        <span className="switch__label" id={id ? `${id}-label` : undefined}>
          {label}
        </span>
        {description ? <span className="switch__desc">{description}</span> : null}
      </div>
      <button
        type="button"
        className="switch__control"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        disabled={disabled}
        onClick={() => onChange(!checked)}
      >
        <span className="switch__thumb" aria-hidden="true" />
      </button>
    </div>
  );
}
