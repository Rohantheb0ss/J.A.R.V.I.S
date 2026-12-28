import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { Check } from "lucide-react";

export type KeyStatus = {
  source: "missing" | "environment" | "session" | "saved" | "unavailable";
  saved: boolean;
  unreadable: boolean;
};
export type Provider = "gemini" | "exa";
export type KeyAction = { pending?: boolean; error?: string };

type Props = {
  provider: Provider;
  status?: KeyStatus;
  service: string;
  disabled: boolean;
  access?: boolean;
  action?: KeyAction;
  field?: RefObject<HTMLInputElement | null>;
  change: (provider: Provider, entry?: { key: string; remember: boolean }) => void;
  children?: ReactNode;
};

export function ProviderKey({ provider, status, service, disabled, access = true, action, field, change, children }: Props) {
  const name = provider === "gemini" ? "Gemini" : "Exa";
  const localField = useRef<HTMLInputElement>(null);
  const input = field ?? localField;
  const replace = useRef<HTMLButtonElement>(null);
  // Editing refers only to this confirmed snapshot. A new receipt closes the editor.
  const [editing, setEditing] = useState<KeyStatus>();
  const replacing = !!status && editing === status;
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (status || !access) return;
    const timer = window.setTimeout(() => setLate(true), 10000);
    return () => window.clearTimeout(timer);
  }, [status, access]);
  const locked = disabled || action?.pending;
  const session = status?.source === "session";
  const saved = status?.saved;
  const [invalid, setInvalid] = useState(false);
  const heading = provider + "-heading";

  return <section className="gemini-access provider-key" aria-labelledby={heading}>
    <div className="key-heading">
      <h4 id={heading}>{provider === "gemini" ? "Gemini Live" : "Web search · Exa"}</h4>
      {access && <span role="status" className="key-storage" data-saved={saved}>
        {!status ? late ? "Could not read key status. Reopen J.A.R.V.I.S." : "Checking key status…"
          : status.unreadable ? "Saved key unreadable"
          : saved ? <><Check aria-hidden="true"/>Key saved on this Windows account</> : "No saved key"}
      </span>}
      <span className="key-service">{service}</span>
    </div>
    {!access ? <p>Launch with --allow-web to set up web search.</p> : status && <>
      {status.unreadable && <p role="alert">The Windows key store is unreadable. Replace or forget the key, or use a session key.</p>}
      {session ? <p>Session key {saved ? "overrides the saved key. Forgetting clears both keys." : "active until you quit."}</p>
        : status.source === "environment" ? <p>{name} uses the environment variable <code>{provider === "gemini" ? "GEMINI_API_KEY" : "EXA_API_KEY"}</code>.</p>
        : status.source === "saved" ? <p>{name} uses the saved key when requested. Saving a key doesn’t test it.</p>
        : !status.unreadable && <p>{provider === "gemini" ? "Enter a Google AI Studio API key for voice." : "Enter an Exa API key for approved web searches."}</p>}
      <div className="key-controls">
        {saved && !replacing ? <button ref={replace} type="button" disabled={locked}
          onClick={() => { setInvalid(false); setEditing(status); }}>Replace key</button> :
          <form autoComplete="off" onSubmit={event => {
            event.preventDefault();
            const field = input.current;
            if (!field || locked) return;
            const key = field.value.trim();
            field.value = "";
            setInvalid(!key);
            const id = (event.nativeEvent as SubmitEvent).submitter?.id;
            if (key && (id === "save-" + provider || id === "session-" + provider))
              change(provider, { key, remember: id === "save-" + provider });
          }}>
            <input ref={input} name={provider} type="password" aria-label={name + " API key"}
              autoFocus={replacing} autoComplete="off" spellCheck={false} maxLength={512}
              placeholder={replacing ? "New " + name + " API key" : name + " API key"} required disabled={locked}/>
            <button type="submit" id={"save-" + provider} disabled={locked}>{replacing ? "Save" : "Save securely"}</button>
            {(!saved || provider === "exa") && <button type="submit" id={"session-" + provider} disabled={locked}>Use for session</button>}
            {replacing && <button type="button" disabled={action?.pending} onClick={() => {
              if (input.current) input.current.value = "";
              setInvalid(false);
              setEditing(undefined);
              requestAnimationFrame(() => replace.current?.focus());
            }}>Cancel</button>}
          </form>}
        {!replacing && (saved || status.unreadable || session) &&
          <button type="button" disabled={locked} onClick={() => change(provider)}>
            {saved || status.unreadable ? "Forget saved key" : "Clear session key"}
          </button>}
      </div>
      {invalid && <p role="alert">Enter an API key.</p>}
      {action?.pending && <p role="status">Updating key…</p>}
      {action?.error && <p role="alert">{action.error}</p>}
      {children}
    </>}
  </section>;
}
