import { study } from "./study";
import { reconstruct } from "./replay";
onmessage = ({ data: { rows, c } }) => postMessage(study(reconstruct(rows), c));
