import React from "react";
import ReactDOM from "react-dom/client";
import StartMenu from "./StartMenu";
import { initI18n } from "./i18n";
import "./StartMenu.css";

document.addEventListener("contextmenu", (e) => e.preventDefault());

initI18n();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
	<React.StrictMode>
		<StartMenu />
	</React.StrictMode>
);
