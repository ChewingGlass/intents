import {
  RiArrowGoBackFill,
  RiArrowGoBackLine,
  RiArrowLeftRightFill,
  RiArrowLeftRightLine,
  RiCheckDoubleFill,
  RiCheckDoubleLine,
  RiContactsBookFill,
  RiContactsBookLine,
  RiGroupFill,
  RiGroupLine,
  RiHandCoinFill,
  RiHandCoinLine,
  RiImageAddFill,
  RiImageAddLine,
  RiInboxUnarchiveFill,
  RiInboxUnarchiveLine,
  RiRocket2Fill,
  RiRocket2Line,
  RiSendPlaneFill,
  RiSendPlaneLine,
  RiStackFill,
  RiStackLine,
  RiThumbUpFill,
  RiThumbUpLine,
  RiUserAddFill,
  RiUserAddLine,
} from "@remixicon/react";
import { icon } from "@solana/ui/icon";
import type { ReactNode } from "react";

import type { ActionId } from "./data";

export const SendIcon = icon(RiSendPlaneLine, RiSendPlaneFill);
const ProposeIcon = icon(RiGroupLine, RiGroupFill);
const ApproveIcon = icon(RiThumbUpLine, RiThumbUpFill);
const ExecuteIcon = icon(RiCheckDoubleLine, RiCheckDoubleFill);
const AddMemberIcon = icon(RiUserAddLine, RiUserAddFill);
const ContactIcon = icon(RiContactsBookLine, RiContactsBookFill);
const StakeIcon = icon(RiStackLine, RiStackFill);
const UnstakeIcon = icon(RiArrowGoBackLine, RiArrowGoBackFill);
const DepositIcon = icon(RiHandCoinLine, RiHandCoinFill);
const WithdrawIcon = icon(RiInboxUnarchiveLine, RiInboxUnarchiveFill);
const SwapIcon = icon(RiArrowLeftRightLine, RiArrowLeftRightFill);
const LaunchIcon = icon(RiRocket2Line, RiRocket2Fill);
const MintIcon = icon(RiImageAddLine, RiImageAddFill);

export const ACTION_ICONS: Record<ActionId, ReactNode> = {
  send: <SendIcon />,
  swap: <SwapIcon />,
  launch: <LaunchIcon />,
  mint: <MintIcon />,
  stake: <StakeIcon />,
  unstake: <UnstakeIcon />,
  deposit: <DepositIcon />,
  withdraw: <WithdrawIcon />,
  propose: <ProposeIcon />,
  approve: <ApproveIcon />,
  execute: <ExecuteIcon />,
  addMember: <AddMemberIcon />,
  contact: <ContactIcon />,
};
