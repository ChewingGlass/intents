import "@/main.css";
import "./primer.css";

import { createRoot } from "react-dom/client";

import { followColorMode } from "@/color-mode";

import { Primer } from "./Primer";

followColorMode();

const container = document.getElementById("root");
if (container !== null) createRoot(container).render(<Primer />);
