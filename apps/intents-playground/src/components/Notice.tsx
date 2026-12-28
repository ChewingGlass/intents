import {
  RiAlertFill,
  RiCheckboxCircleFill,
  RiErrorWarningFill,
  RiInformationFill,
} from "@remixicon/react";
import { Alert } from "@solana/ui/alert";
import type { ReactNode } from "react";

export type NoticeTone = "neutral" | "info" | "success" | "warning" | "danger";

const ICONS: Record<NoticeTone, ReactNode> = {
  neutral: <RiInformationFill aria-hidden />,
  info: <RiInformationFill aria-hidden />,
  success: <RiCheckboxCircleFill aria-hidden />,
  warning: <RiAlertFill aria-hidden />,
  danger: <RiErrorWarningFill aria-hidden />,
};

/// An alert with the icon of its tone, an optional title, and its text.
export function Notice(props: {
  tone: NoticeTone;
  title?: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Alert.Root tone={props.tone}>
      {ICONS[props.tone]}
      <div className="flex min-w-0 flex-1 flex-col gap-1 wrap-anywhere">
        {props.title !== undefined && <Alert.Title>{props.title}</Alert.Title>}
        <Alert.Description render={<div />}>{props.children}</Alert.Description>
        {props.action}
      </div>
    </Alert.Root>
  );
}
