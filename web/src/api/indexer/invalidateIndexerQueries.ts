import type { QueryClient } from '@tanstack/react-query'

import { borrowerQueryKeys, lenderQueryKeys, offersQueryKeys } from './queryKeys'

export function invalidateAllIndexerQueries(queryClient: QueryClient): void {
  const roots = [offersQueryKeys.all(), borrowerQueryKeys.all(), lenderQueryKeys.all()]
  for (const queryKey of roots) {
    queryClient.invalidateQueries({ queryKey })
  }
}
