import { useRef } from "react";

// Arm physical takeover only after the confirming key or pointer is released.
export function ReleaseApproval({approve, label}: {approve: () => void; label: string}) {
  const pressed = useRef("");
  return <button type="button" className="primary" onClick={approve}
    onBlur={() => { pressed.current = ""; }}
    onKeyDown={event => {
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      if (!event.repeat && !event.nativeEvent.isComposing) pressed.current = event.key;
    }}
    onKeyUp={event => {
      if (!pressed.current || pressed.current !== event.key) return;
      event.preventDefault();
      pressed.current = "";
      approve();
    }}>{label}</button>;
}
