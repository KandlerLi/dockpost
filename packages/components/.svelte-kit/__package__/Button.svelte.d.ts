import type { Snippet } from "svelte";
import type { HTMLButtonAttributes } from "svelte/elements";
type $$ComponentProps = HTMLButtonAttributes & {
    variant?: "default" | "primary" | "quiet";
    children: Snippet;
};
declare const Button: import("svelte").Component<$$ComponentProps, {}, "">;
type Button = ReturnType<typeof Button>;
export default Button;
