#include <stdbool.h>

// See rust-core/src/lib.rs.
void im_run(const char *_Nonnull command, const char *_Nonnull pairing,
            void (*_Nonnull emit)(void *_Nonnull context, const char *_Nullable event),
            void *_Nonnull context);
bool im_tunnel(void);
