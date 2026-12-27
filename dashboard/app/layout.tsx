export const dynamic = "force-dynamic";
import "@fontsource-variable/inter/index.css";
import "./style.css";
import "./terminal.css";
export const metadata = { title: "QuantForge · Research" };
export default function Layout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en">
      <body>{children}</body>
    </html>
  );
}
