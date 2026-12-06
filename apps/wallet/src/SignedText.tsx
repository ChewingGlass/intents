/// A text as the owner's wallet shows it, with its line breaks.
export function TextBox(props: { text: string }) {
  return (
    <pre className="signed-text rounded-item bg-emphasized px-md py-sm type-mono-sm text-strong">
      {props.text}
    </pre>
  );
}
