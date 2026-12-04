import {
  RiAddCircleFill,
  RiAddCircleLine,
  RiArrowGoBackFill,
  RiArrowGoBackLine,
  RiArrowLeftRightFill,
  RiArrowLeftRightLine,
  RiCheckDoubleFill,
  RiCheckDoubleLine,
  RiCoinFill,
  RiCoinLine,
  RiContactsBookFill,
  RiContactsBookLine,
  RiEraserFill,
  RiEraserLine,
  RiFileList3Fill,
  RiFileList3Line,
  RiGroupFill,
  RiGroupLine,
  RiHandCoinFill,
  RiHandCoinLine,
  RiImageAddFill,
  RiImageAddLine,
  RiInboxUnarchiveFill,
  RiInboxUnarchiveLine,
  RiPriceTag3Fill,
  RiPriceTag3Line,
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
const CreateTokenIcon = icon(RiCoinLine, RiCoinFill);
const MintTokenIcon = icon(RiAddCircleLine, RiAddCircleFill);
const GenericIcon = icon(RiFileList3Line, RiFileList3Fill);
export const LabelIcon = icon(RiPriceTag3Line, RiPriceTag3Fill);
export const ForgetIcon = icon(RiEraserLine, RiEraserFill);

export const ACTION_ICONS: Record<ActionId | "generic", ReactNode> = {
  generic: <GenericIcon />,
  send: <SendIcon />,
  swap: <SwapIcon />,
  launch: <LaunchIcon />,
  mint: <MintIcon />,
  createToken: <CreateTokenIcon />,
  mintToken: <MintTokenIcon />,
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
