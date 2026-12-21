/**
 * Run before every test of the ui, app and portal projects (angular.json,
 * `setupFiles`): an empty browser storage. The files of a run share one
 * jsdom, so the language or theme a test picks (kept in localStorage)
 * would otherwise reach the next files, depending on their order.
 */
beforeEach(() => localStorage.clear());
