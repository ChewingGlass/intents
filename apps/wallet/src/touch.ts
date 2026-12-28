// A small control that is easy to tap on a phone and keeps its size on a wide screen. Below `md`
// an invisible box around the control takes the taps of a `md` control, 44 px, so the control
// keeps the size that it shows.

/// For a `Button` of size `xs` or `sm`, or any small control. The control must not clip its overflow.
export const TOUCH_BUTTON =
  "max-md:relative max-md:after:absolute max-md:after:inset-y-[min(0px,calc((100%-var(--size-control-md))/2))] max-md:after:inset-x-[min(0px,calc((100%-var(--size-control-md))/2))] max-md:after:content-['']";
