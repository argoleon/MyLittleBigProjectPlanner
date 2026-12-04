import { provideBrowserGlobalErrorListeners } from '@angular/core';
import { bootstrapApplication } from '@angular/platform-browser';

import { Bench } from './bench';

bootstrapApplication(Bench, { providers: [provideBrowserGlobalErrorListeners()] }).catch((error) =>
  console.error(error),
);
