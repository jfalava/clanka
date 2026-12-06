// `irm https://clanka.jfa.dev/install.ps1 | iex`: the installer is
// hermes/install.ps1, served as it is, so there is one script to keep.
import script from "../../../hermes/install.ps1?raw";

export const prerender = true;

export function GET() {
  return new Response(script, {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
}
