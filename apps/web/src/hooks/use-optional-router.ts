import { useRouter } from "@tanstack/react-router";

/**
 * Returns the active TanStack Router instance or `undefined` when rendered
 * outside `RouterProvider` (such as unit tests).
 */
export function useOptionalRouter(): ReturnType<typeof useRouter> | undefined {
  // SAFETY: `useRouter({ warn: false })` returns `undefined` at runtime outside `RouterProvider`.
  return useRouter({ warn: false }) as ReturnType<typeof useRouter> | undefined;
}
