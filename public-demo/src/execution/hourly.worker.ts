import { evaluate, type Match } from "./hourly";
self.onmessage = ({ data: { matches, c } }) =>
  self.postMessage(matches.map((m: Match) => evaluate(m, c, false).summary));
