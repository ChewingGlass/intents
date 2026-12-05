/// A text as the owner's wallet shows it, with its line breaks.
export function TextBox(props: { text: string }) {
  return (
    <pre className="signed-text m-0 rounded-[12px] bg-bk-page px-4 py-3.5 font-bk-mono text-[12px] leading-[1.55] text-bk-ink">
      {props.text}
    </pre>
  );
}
